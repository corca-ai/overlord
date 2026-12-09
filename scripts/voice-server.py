#!/usr/bin/env python3
"""Local loopback Qwen3-ASR (MLX) HTTP transcription server for Overlord.

Listens on 127.0.0.1:7379 by default and exposes:
  GET  /health     -> {"ok": true, "model": "..."}
  POST /transcribe -> {"audio_base64", "mime", "language", "context"} -> {"text", "language", "elapsed_ms"}
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import mlx_qwen3_asr

MAX_BODY_BYTES = 16 * 1024 * 1024
FFMPEG_TIMEOUT_SECS = 20

_infer_lock = threading.Lock()
_session: mlx_qwen3_asr.Session | None = None
_model_id = "Qwen/Qwen3-ASR-1.7B"


def get_session() -> mlx_qwen3_asr.Session:
    global _session
    if _session is None:
        _session = mlx_qwen3_asr.Session(model=_model_id)
    return _session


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
            "16000",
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
    lang = body.get("language") if isinstance(body.get("language"), str) else ""
    lang = lang.strip()
    if lang.lower() in ("", "auto"):
        lang = None
    context = body.get("context") if isinstance(body.get("context"), str) else ""
    context = context.strip()[:2000]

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


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt: str, *args: object) -> None:
        sys.stderr.write(f"overlord-voice: {fmt % args}\n")

    def send_json(self, status: int, payload: dict) -> None:
        raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self) -> None:
        if self.path == "/health":
            self.send_json(200, {"ok": True, "model": _model_id, "loaded": _session is not None})
            return
        self.send_json(404, {"error": "not found"})

    def do_POST(self) -> None:
        if self.path != "/transcribe":
            self.send_json(404, {"error": "not found"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
        except ValueError:
            self.send_json(400, {"error": "invalid Content-Length"})
            return
        if length <= 0 or length > MAX_BODY_BYTES:
            self.send_json(413, {"error": "audio payload too large or empty"})
            return
        try:
            body = json.loads(self.rfile.read(length))
            if not isinstance(body, dict):
                raise ValueError("JSON body must be an object")
            out = transcribe_payload(body)
            self.send_json(200, out)
        except ValueError as exc:
            self.send_json(400, {"error": str(exc)})
        except Exception as exc:
            self.send_json(500, {"error": str(exc)})


def main() -> None:
    global _model_id
    parser = argparse.ArgumentParser(description="Overlord local Qwen3-ASR MLX voice server")
    parser.add_argument("--listen", default=os.environ.get("OVERLORD_VOICE_LISTEN", "127.0.0.1:7379"))
    parser.add_argument("--model", default=os.environ.get("OVERLORD_VOICE_MODEL", "Qwen/Qwen3-ASR-1.7B"))
    parser.add_argument("--lazy", action="store_true", help="Load model on first request instead of startup")
    args = parser.parse_args()

    _model_id = args.model
    host, _, port_s = args.listen.rpartition(":")
    host = host or "127.0.0.1"
    port = int(port_s)

    if not args.lazy:
        sys.stderr.write(f"overlord-voice: loading {_model_id}...\n")
        with _infer_lock:
            get_session()
        sys.stderr.write(f"overlord-voice: ready on http://{host}:{port}\n")

    server = ThreadingHTTPServer((host, port), Handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
