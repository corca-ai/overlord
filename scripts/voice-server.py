#!/usr/bin/env python3
"""Local loopback Qwen3-ASR (MLX) HTTP transcription server for Overlord.

Listens on 127.0.0.1:7379 by default and exposes:
  GET  /health        -> {"ok": true, "model": "..."}
  POST /transcribe    -> {"audio_base64", "mime", "language", "context"} -> {"text", "language", "elapsed_ms"}
  POST /stream/start  -> {"language", "context"} -> {"stream_id", "sample_rate"}
  POST /stream/chunk  -> {"stream_id", "pcm_s16le_base64"} -> {"text", "stable_text", "language"}
  POST /stream/finish -> {"stream_id", "pcm_s16le_base64"} -> {"text", "stable_text", "language", "elapsed_ms"}
  POST /stream/cancel -> {"stream_id"} -> {"ok": true}
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import secrets
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import mlx_qwen3_asr
import numpy as np

MAX_BODY_BYTES = 16 * 1024 * 1024
FFMPEG_TIMEOUT_SECS = 20
STREAM_IDLE_TTL_SECS = 90.0
MAX_ACTIVE_STREAMS = 8
SAMPLE_RATE = 16000
PRE_ROLL_SAMPLES = 4000  # 0.25s pre-roll so the first syllable is never clipped
SPEECH_RMS_THRESHOLD = 0.008
SPEECH_PEAK_THRESHOLD = 0.035
MAX_TRAILING_SILENT_CHUNKS = 1  # Feed at most 1 silent chunk (~0.5s) to close the last word


def strip_context_echo(text: str, context: str) -> str:
    """Remove verbatim multi-term context prompt echoes that Qwen3-ASR can emit on silence."""
    clean = text.strip()
    ctx = context.strip()
    if not clean or not ctx or "," not in ctx:
        return clean
    terms = [t.strip() for t in ctx.split(",") if t.strip()]
    if len(terms) < 2:
        return clean
    anchor = f"{terms[0]}, {terms[1]}"
    idx = clean.lower().find(anchor.lower())
    if idx != -1:
        return clean[:idx].strip()
    return clean

_infer_lock = threading.Lock()
_streams_lock = threading.Lock()
_session: mlx_qwen3_asr.Session | None = None
_model_id = "Qwen/Qwen3-ASR-1.7B"
_streams: dict[str, dict] = {}


def get_session() -> mlx_qwen3_asr.Session:
    global _session
    if _session is None:
        _session = mlx_qwen3_asr.Session(model=_model_id)
    return _session


def normalize_lang(raw: object) -> str | None:
    lang = raw.strip() if isinstance(raw, str) else ""
    return None if lang.lower() in ("", "auto") else lang


def normalize_context(raw: object) -> str:
    return raw.strip()[:2000] if isinstance(raw, str) else ""


def decode_pcm_s16le(raw_b64: object) -> np.ndarray:
    if not isinstance(raw_b64, str) or not raw_b64:
        return np.array([], dtype=np.float32)
    try:
        raw = base64.b64decode(raw_b64, validate=True)
    except Exception as exc:
        raise ValueError(f"invalid base64 pcm: {exc}") from exc
    if len(raw) % 2 != 0:
        raise ValueError("odd byte length for s16le pcm")
    if not raw:
        return np.array([], dtype=np.float32)
    return np.frombuffer(raw, dtype="<i2").astype(np.float32) / 32768.0


def gc_streams_locked(now: float) -> None:
    expired = [sid for sid, entry in _streams.items() if now - entry["touched"] > STREAM_IDLE_TTL_SECS]
    for sid in expired:
        _streams.pop(sid, None)
    while len(_streams) >= MAX_ACTIVE_STREAMS:
        oldest = min(_streams.items(), key=lambda item: item[1]["touched"])[0]
        _streams.pop(oldest, None)


def has_speech_energy(pcm: np.ndarray) -> bool:
    if pcm.size == 0:
        return False
    rms = float(np.sqrt(np.mean(pcm * pcm)))
    peak = float(np.max(np.abs(pcm)))
    return rms >= SPEECH_RMS_THRESHOLD or peak >= SPEECH_PEAK_THRESHOLD


def stream_start(body: dict) -> dict:
    lang = normalize_lang(body.get("language"))
    context = normalize_context(body.get("context"))
    with _infer_lock:
        state = get_session().init_streaming(
            context=context,
            language=lang,
            chunk_size_sec=1.0,
            unfixed_chunk_num=2,
            unfixed_token_num=5,
            sample_rate=SAMPLE_RATE,
            reuse_window_prefix=True,
            commit_at_silence=True,
        )
    sid = secrets.token_hex(12)
    now = time.monotonic()
    with _streams_lock:
        gc_streams_locked(now)
        _streams[sid] = {
            "state": state,
            "started": now,
            "touched": now,
            "has_speech": False,
            "silent_chunks": 0,
            "pre_roll": np.array([], dtype=np.float32),
            "context": context,
        }
    return {"stream_id": sid, "sample_rate": SAMPLE_RATE}


def stream_chunk(body: dict) -> dict:
    sid = body.get("stream_id")
    if not isinstance(sid, str) or not sid:
        raise ValueError("missing stream_id")
    pcm = decode_pcm_s16le(body.get("pcm_s16le_base64"))
    with _streams_lock:
        entry = _streams.get(sid)
        if entry is None:
            raise KeyError("unknown or expired stream_id")
        entry["touched"] = time.monotonic()
        ctx = entry["context"]
        state = entry["state"]
        speech = has_speech_energy(pcm)
        if not entry["has_speech"]:
            if not speech:
                if pcm.size > 0:
                    entry["pre_roll"] = np.concatenate([entry["pre_roll"], pcm])[-PRE_ROLL_SAMPLES:]
                return {"text": "", "stable_text": "", "language": ""}
            entry["has_speech"] = True
            entry["silent_chunks"] = 0
            if entry["pre_roll"].size > 0:
                pcm = np.concatenate([entry["pre_roll"], pcm])
                entry["pre_roll"] = np.array([], dtype=np.float32)
        elif not speech:
            entry["silent_chunks"] += 1
            if pcm.size > 0:
                entry["pre_roll"] = np.concatenate([entry["pre_roll"], pcm])[-PRE_ROLL_SAMPLES:]
            if entry["silent_chunks"] > MAX_TRAILING_SILENT_CHUNKS:
                return {
                    "text": strip_context_echo(state.text or "", ctx),
                    "stable_text": strip_context_echo(state.stable_text or "", ctx),
                    "language": state.language or "",
                }
        else:
            if entry["silent_chunks"] > MAX_TRAILING_SILENT_CHUNKS and entry["pre_roll"].size > 0:
                pcm = np.concatenate([entry["pre_roll"], pcm])
            entry["pre_roll"] = np.array([], dtype=np.float32)
            entry["silent_chunks"] = 0
    if pcm.size > 0:
        with _infer_lock:
            state = get_session().feed_audio(pcm, state)
        with _streams_lock:
            if sid in _streams:
                _streams[sid]["state"] = state
                _streams[sid]["touched"] = time.monotonic()
    return {
        "text": strip_context_echo(state.text or "", ctx),
        "stable_text": strip_context_echo(state.stable_text or "", ctx),
        "language": state.language or "",
    }


def stream_finish(body: dict) -> dict:
    sid = body.get("stream_id")
    if not isinstance(sid, str) or not sid:
        raise ValueError("missing stream_id")
    pcm = decode_pcm_s16le(body.get("pcm_s16le_base64"))
    with _streams_lock:
        entry = _streams.pop(sid, None)
    if entry is None:
        raise KeyError("unknown or expired stream_id")
    ctx = entry["context"]
    if not entry["has_speech"] and not has_speech_energy(pcm):
        return {
            "text": "",
            "stable_text": "",
            "language": "",
            "model": _model_id,
            "elapsed_ms": 0,
        }
    if not entry["has_speech"] and entry["pre_roll"].size > 0:
        pcm = np.concatenate([entry["pre_roll"], pcm])
    if entry["has_speech"] and entry["silent_chunks"] > MAX_TRAILING_SILENT_CHUNKS and not has_speech_energy(pcm):
        pcm = np.array([], dtype=np.float32)
    state = entry["state"]
    started = time.monotonic()
    with _infer_lock:
        sess = get_session()
        if pcm.size > 0:
            state = sess.feed_audio(pcm, state)
        state = sess.finish_streaming(state)
    elapsed_ms = int((time.monotonic() - started) * 1000)
    text = strip_context_echo(state.text or "", ctx)
    return {
        "text": text,
        "stable_text": text,
        "language": state.language or "",
        "model": _model_id,
        "elapsed_ms": elapsed_ms,
    }


def stream_cancel(body: dict) -> dict:
    sid = body.get("stream_id")
    if isinstance(sid, str) and sid:
        with _streams_lock:
            _streams.pop(sid, None)
    return {"ok": True}


def ext_for_mime(mime: str) -> str:
    lower = mime.lower()
    if "mp4" in lower or "m4a" in lower or "aac" in lower:
        return ".m4a"
    if "ogg" in lower or "opus" in lower:
        return ".ogg"
    if "wav" in lower:
        return ".wav"
    if "mpeg" in lower or "mp3" in lower:
        return ".mp3"
    return ".webm"


def to_wav_16k(audio_bytes: bytes, mime: str, workdir: str) -> str:
    src = os.path.join(workdir, "input" + ext_for_mime(mime))
    dst = os.path.join(workdir, "audio.wav")
    with open(src, "wb") as f:
        f.write(audio_bytes)
    proc = subprocess.run(
        [
            "ffmpeg",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            src,
            "-ar",
            str(SAMPLE_RATE),
            "-ac",
            "1",
            "-f",
            "wav",
            dst,
        ],
        capture_output=True,
        timeout=FFMPEG_TIMEOUT_SECS,
        check=False,
    )
    if proc.returncode != 0:
        detail = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"ffmpeg decode failed: {detail or proc.returncode}")
    return dst


def transcribe_payload(body: dict) -> dict:
    raw_b64 = body.get("audio_base64")
    if not isinstance(raw_b64, str) or not raw_b64:
        raise ValueError("missing audio_base64")
    try:
        audio_bytes = base64.b64decode(raw_b64, validate=True)
    except Exception as exc:
        raise ValueError(f"invalid base64 audio: {exc}") from exc
    if not audio_bytes:
        raise ValueError("empty audio")
    mime = body.get("mime") if isinstance(body.get("mime"), str) else "audio/webm"
    lang = normalize_lang(body.get("language"))
    context = normalize_context(body.get("context"))

    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="overlord-voice-") as workdir:
        wav_path = to_wav_16k(audio_bytes, mime, workdir)
        with _infer_lock:
            result = get_session().transcribe(wav_path, context=context, language=lang)
    elapsed_ms = int((time.monotonic() - started) * 1000)
    return {
        "text": (result.text or "").strip(),
        "language": result.language or "",
        "model": _model_id,
        "elapsed_ms": elapsed_ms,
    }


POST_ROUTES = {
    "/transcribe": transcribe_payload,
    "/stream/start": stream_start,
    "/stream/chunk": stream_chunk,
    "/stream/finish": stream_finish,
    "/stream/cancel": stream_cancel,
}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt: str, *args: object) -> None:
        sys.stderr.write(f"overlord-voice: {fmt % args}\n")

    def send_json(self, status: int, payload: dict) -> None:
        raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self) -> None:  # noqa: N802
        if self.path.split("?", 1)[0] == "/health":
            self.send_json(200, {"ok": True, "model": _model_id, "loaded": _session is not None, "streaming": True})
            return
        self.send_json(404, {"error": "not found"})

    def do_POST(self) -> None:  # noqa: N802
        handler = POST_ROUTES.get(self.path.split("?", 1)[0])
        if handler is None:
            self.send_json(404, {"error": "not found"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
        except ValueError:
            self.send_json(400, {"error": "invalid content-length"})
            return
        if length <= 0 or length > MAX_BODY_BYTES:
            self.send_json(413, {"error": "body too large or empty"})
            return
        try:
            body = json.loads(self.rfile.read(length))
            if not isinstance(body, dict):
                raise ValueError("json object expected")
            result = handler(body)
        except KeyError as exc:
            self.send_json(404, {"error": str(exc).strip("'")})
            return
        except ValueError as exc:
            self.send_json(400, {"error": str(exc)})
            return
        except Exception as exc:
            self.send_json(500, {"error": str(exc)})
            return
        self.send_json(200, result)


def main() -> None:
    global _model_id
    parser = argparse.ArgumentParser(description="Overlord local Qwen3-ASR (MLX) voice server")
    parser.add_argument("--listen", default="", help="host:port shorthand (overrides --host/--port)")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=7379)
    parser.add_argument("--model", default=os.environ.get("OVERLORD_VOICE_MODEL", "Qwen/Qwen3-ASR-1.7B"))
    parser.add_argument("--preload", action="store_true", help="Load model weights at startup")
    args = parser.parse_args()
    host, port = args.host, args.port
    if args.listen and ":" in args.listen:
        host, port_str = args.listen.rsplit(":", 1)
        port = int(port_str)
    _model_id = args.model
    if args.preload:
        sys.stderr.write(f"overlord-voice: preloading {_model_id}...\n")
        get_session()
    server = ThreadingHTTPServer((host, port), Handler)
    sys.stderr.write(f"overlord-voice: listening on http://{host}:{port} (model={_model_id})\n")
    server.serve_forever()


if __name__ == "__main__":
    main()
