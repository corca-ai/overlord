#!/usr/bin/env python3
"""Local loopback Qwen3-ASR (MLX) HTTP transcription server for Overlord.

Listens on 127.0.0.1:7379 by default and exposes:
  GET  /health         -> {"ok": true, "model": "...", "loaded": bool, "streaming": true, "speaker": bool}
  GET  /speaker/status -> {"available": bool, "enabled": bool, "samples": int, "threshold": float}
  POST /speaker/enroll -> {"pcm_s16le_base64"} -> {"enabled", "samples", "similarity_before", "similarity_after"}
  POST /speaker/clear  -> {} -> {"enabled": false, "samples": 0}
  POST /transcribe     -> {"audio_base64", "mime", "language", "context"} -> {"text", "language", "elapsed_ms"}
  POST /stream/start   -> {"language", "context"} -> {"stream_id", "sample_rate"}
  POST /stream/chunk   -> {"stream_id", "pcm_s16le_base64"} -> {"text", "stable_text", "language"}
  POST /stream/finish  -> {"stream_id", "pcm_s16le_base64"} -> {"text", "stable_text", "language", "elapsed_ms"}
  POST /stream/cancel  -> {"stream_id"} -> {"ok": true}
"""

from __future__ import annotations

import argparse
import base64
import importlib.util
import io
import json
import os
import re
import secrets
import subprocess
import sys
import tempfile
import threading
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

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
MAX_TRAILING_SILENT_CHUNKS = 1
SAMPLE_ID = re.compile(r"sample_\d{1,12}")
SPEAKER_VERIFY_SAMPLES = 16000  # 1.0s minimum for reliable streaming ECAPA check
SPEAKER_WINDOW_SAMPLES = 24000  # 1.5s sliding window
SPEAKER_MIN_FINISH_SAMPLES = 4800  # 0.3s minimum for short single-word finish check
EMBED_DIM = 192
SPEAKER_MODEL_SOURCE = "speechbrain/spkrec-ecapa-voxceleb"

_infer_lock = threading.Lock()
_streams_lock = threading.Lock()
_session: mlx_qwen3_asr.Session | None = None
_model_id = "Qwen/Qwen3-ASR-1.7B"
_streams: dict[str, dict] = {}


def normalize_embedding(vector: np.ndarray) -> np.ndarray:
    vec = np.asarray(vector, dtype=np.float32)
    if vec.shape != (EMBED_DIM,) or not np.isfinite(vec).all():
        raise ValueError(f"voiceprint must be a finite {EMBED_DIM}-dimensional vector")
    norm = float(np.linalg.norm(vec))
    if not np.isfinite(norm) or norm <= 0:
        raise ValueError("voiceprint has no valid magnitude")
    return vec / norm


class SpeakerVerifier:
    """Optional ECAPA-TDNN speaker verifier with on-device enrollment."""

    def __init__(self, base_dir: Path, threshold: float) -> None:
        self.base_dir = base_dir
        self.voiceprint_path = base_dir / "voiceprint.npy"
        self.enroll_dir = base_dir / "enrollment"
        self.labels_path = base_dir / "labels.json"
        self.model_dir = base_dir / "models" / "spkrec-ecapa-voxceleb"
        self.threshold = threshold
        self._lock = threading.Lock()
        self._classifier = None
        self.reference: np.ndarray | None = None
        self.available = importlib.util.find_spec("speechbrain") is not None and importlib.util.find_spec("torch") is not None

    def sample_paths(self) -> list[Path]:
        if not self.enroll_dir.exists():
            return []
        paths = [p for p in self.enroll_dir.glob("sample_*.npy") if p.stem.split("_")[1].isdigit()]
        return sorted(paths, key=lambda p: int(p.stem.split("_")[1]))

    def enabled(self) -> bool:
        return self.available and self.reference is not None

    def _ensure_classifier(self):
        if self._classifier is not None:
            return self._classifier
        if not self.available:
            raise RuntimeError("speechbrain is not installed (run install-voice.sh --speaker)")
        from speechbrain.inference.classifiers import EncoderClassifier

        self.model_dir.mkdir(parents=True, exist_ok=True)
        self._classifier = EncoderClassifier.from_hparams(
            source=SPEAKER_MODEL_SOURCE,
            savedir=str(self.model_dir),
            run_opts={"device": "cpu"},
        )
        return self._classifier

    def load_if_present(self) -> None:
        if not self.available or not self.voiceprint_path.exists():
            return
        with self._lock:
            self.reference = normalize_embedding(np.load(self.voiceprint_path, allow_pickle=False))
            self._ensure_classifier()
        sys.stderr.write(
            f"overlord-voice: speaker verification active (samples={len(self.sample_paths())}, threshold={self.threshold:.2f})\n"
        )

    def embed(self, pcm: np.ndarray) -> np.ndarray:
        import torch

        with self._lock:
            clf = self._ensure_classifier()
            signal = torch.from_numpy(np.asarray(pcm, dtype=np.float32)).unsqueeze(0)
            with torch.inference_mode():
                out = clf.encode_batch(signal)
            return normalize_embedding(out.squeeze().cpu().numpy())

    def similarity(self, pcm: np.ndarray) -> float:
        ref = self.reference
        if ref is None:
            return 1.0
        return float(np.dot(ref, self.embed(pcm)))

    def _load_labels(self) -> dict[str, str]:
        if not self.labels_path.exists():
            return {}
        try:
            data = json.loads(self.labels_path.read_text("utf-8"))
            if isinstance(data, dict):
                return {str(k): str(v).strip()[:64] for k, v in data.items() if isinstance(k, str) and isinstance(v, str)}
        except Exception:
            pass
        return {}

    def _save_labels(self, labels: dict[str, str]) -> None:
        self.labels_path.parent.mkdir(parents=True, exist_ok=True)
        tmp_path: Path | None = None
        try:
            with tempfile.NamedTemporaryFile(
                mode="w", encoding="utf-8", dir=self.labels_path.parent, suffix=".json", delete=False
            ) as out:
                tmp_path = Path(out.name)
                json.dump(labels, out, ensure_ascii=False, indent=2)
            os.replace(tmp_path, self.labels_path)
        finally:
            if tmp_path is not None:
                tmp_path.unlink(missing_ok=True)

    def status(self) -> dict:
        paths = self.sample_paths()
        labels = self._load_labels()
        items = []
        for p in paths:
            try:
                n_samples = int(np.load(p, mmap_mode="r", allow_pickle=False).shape[0])
                dur = round(n_samples / SAMPLE_RATE, 1)
            except Exception:
                dur = 0.0
            items.append({"id": p.stem, "label": labels.get(p.stem, ""), "duration_sec": dur})
        return {
            "available": self.available,
            "enabled": self.enabled(),
            "samples": len(paths),
            "threshold": self.threshold,
            "items": items,
        }

    def sample_wav_bytes(self, sample_id: str) -> bytes:
        if not SAMPLE_ID.fullmatch(sample_id):
            raise ValueError("invalid sample id")
        path = self.enroll_dir / f"{sample_id}.npy"
        if not path.exists():
            raise KeyError("sample not found")
        pcm = np.clip(np.load(path, allow_pickle=False), -1.0, 1.0)
        pcm16 = (pcm * 32767.0).astype("<i2")
        buf = io.BytesIO()
        with wave.open(buf, "wb") as wf:
            wf.setnchannels(1)
            wf.setsampwidth(2)
            wf.setframerate(SAMPLE_RATE)
            wf.writeframes(pcm16.tobytes())
        return buf.getvalue()

    def _recompute_from_disk(self) -> np.ndarray | None:
        all_paths = self.sample_paths()
        if not all_paths:
            with self._lock:
                self.reference = None
            self.voiceprint_path.unlink(missing_ok=True)
            return None
        embeddings = [self.embed(np.load(p, allow_pickle=False)) for p in all_paths]
        new_ref = normalize_embedding(np.mean(np.stack(embeddings), axis=0))
        self._save_atomic(new_ref)
        with self._lock:
            self.reference = new_ref
        return new_ref

    def enroll(self, pcm: np.ndarray, label: str = "", wanted_id: object = None) -> dict:
        if pcm.size < SAMPLE_RATE * 1.5:
            raise ValueError("sample too short (need at least 1.5 seconds of audio)")
        if not has_speech_energy(pcm):
            raise ValueError("no speech detected in sample")
        vec = self.embed(pcm)
        sim_before = float(np.dot(self.reference, vec)) if self.reference is not None else None
        self.enroll_dir.mkdir(parents=True, exist_ok=True)
        existing = self.sample_paths()
        next_idx = (int(existing[-1].stem.split("_")[1]) + 1) if existing else 0
        sample_id = f"sample_{next_idx:02d}"
        # The same recording goes by one name on every host, or deleting it would hit others.
        if isinstance(wanted_id, str) and SAMPLE_ID.fullmatch(wanted_id):
            sample_id = wanted_id
        sample_path = self.enroll_dir / f"{sample_id}.npy"
        np.save(sample_path, np.asarray(pcm, dtype=np.float32))
        clean_label = label.strip()[:64]
        if clean_label:
            labels = self._load_labels()
            labels[sample_id] = clean_label
            self._save_labels(labels)
        new_ref = self._recompute_from_disk()
        sim_after = float(np.dot(new_ref, vec)) if new_ref is not None else 1.0
        sys.stderr.write(
            f"overlord-voice: enrolled {sample_path.name} (total={len(self.sample_paths())}, sim_after={sim_after:+.3f})\n"
        )
        return {
            **self.status(),
            "similarity_before": round(sim_before, 3) if sim_before is not None else None,
            "similarity_after": round(sim_after, 3),
        }

    def rename(self, sample_id: str, label: str) -> dict:
        if not SAMPLE_ID.fullmatch(sample_id):
            raise ValueError("invalid sample id")
        if not (self.enroll_dir / f"{sample_id}.npy").exists():
            raise KeyError("sample not found")
        labels = self._load_labels()
        clean = label.strip()[:64]
        if clean:
            labels[sample_id] = clean
        else:
            labels.pop(sample_id, None)
        self._save_labels(labels)
        return self.status()

    def delete(self, sample_id: str) -> dict:
        if not SAMPLE_ID.fullmatch(sample_id):
            raise ValueError("invalid sample id")
        path = self.enroll_dir / f"{sample_id}.npy"
        if not path.exists():
            raise KeyError("sample not found")
        path.unlink()
        labels = self._load_labels()
        if sample_id in labels:
            labels.pop(sample_id, None)
            self._save_labels(labels)
        self._recompute_from_disk()
        sys.stderr.write(f"overlord-voice: deleted {sample_id} (remaining={len(self.sample_paths())})\n")
        return self.status()

    def clear(self) -> dict:
        with self._lock:
            self.reference = None
        self.voiceprint_path.unlink(missing_ok=True)
        self.labels_path.unlink(missing_ok=True)
        for path in self.sample_paths():
            path.unlink(missing_ok=True)
        sys.stderr.write("overlord-voice: cleared voiceprint samples\n")
        return self.status()

    def _save_atomic(self, vector: np.ndarray) -> None:
        self.voiceprint_path.parent.mkdir(parents=True, exist_ok=True)
        tmp_path: Path | None = None
        try:
            with tempfile.NamedTemporaryFile(dir=self.voiceprint_path.parent, suffix=".npy", delete=False) as out:
                tmp_path = Path(out.name)
                np.save(out, vector)
            os.replace(tmp_path, self.voiceprint_path)
        finally:
            if tmp_path is not None:
                tmp_path.unlink(missing_ok=True)


_verifier: SpeakerVerifier | None = None


def get_verifier() -> SpeakerVerifier:
    assert _verifier is not None
    return _verifier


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


def context_pieces(text: str) -> list[str]:
    pieces = (piece.strip().rstrip(".。!?…").lower() for piece in re.split(r"[,\n]", text))
    return [piece for piece in pieces if piece]


def strip_context_echo(text: str, context: str) -> str:
    """Remove verbatim multi-term context prompt echoes that Qwen3-ASR can emit on silence."""
    clean = text.strip()
    ctx = context.strip()
    if not clean or not ctx or "," not in ctx:
        return clean
    terms = context_pieces(ctx)
    if len(terms) < 2:
        return clean
    anchor = re.escape(terms[0]) + r",\s*" + re.escape(terms[1])
    for found in re.finditer(anchor, clean, re.IGNORECASE):
        # Somebody may say the terms too: it is an echo when nothing else follows.
        *whole, last = context_pieces(clean[found.start() :])
        if all(piece in terms for piece in whole) and any(term.startswith(last) for term in terms):
            return clean[: found.start()].strip()
    return clean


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


def has_speech_energy(pcm: np.ndarray) -> bool:
    if pcm.size == 0:
        return False
    rms = float(np.sqrt(np.mean(pcm * pcm)))
    peak = float(np.max(np.abs(pcm)))
    return rms >= SPEECH_RMS_THRESHOLD or peak >= SPEECH_PEAK_THRESHOLD


def gc_streams_locked(now: float) -> None:
    expired = [sid for sid, entry in _streams.items() if now - entry["touched"] > STREAM_IDLE_TTL_SECS]
    for sid in expired:
        _streams.pop(sid, None)
    while len(_streams) >= MAX_ACTIVE_STREAMS:
        oldest = min(_streams.items(), key=lambda item: item[1]["touched"])[0]
        _streams.pop(oldest, None)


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
            "speaker_ok": not get_verifier().enabled(),
            "speaker_buf": np.array([], dtype=np.float32),
            "context": context,
        }
    return {"stream_id": sid, "sample_rate": SAMPLE_RATE}


def stream_result(state, ctx: str) -> dict:
    return {
        "text": strip_context_echo(state.text or "", ctx),
        "stable_text": strip_context_echo(state.stable_text or "", ctx),
        "language": state.language or "",
    }


def stream_chunk(body: dict) -> dict:
    sid = body.get("stream_id")
    if not isinstance(sid, str) or not sid:
        raise ValueError("missing stream_id")
    pcm = decode_pcm_s16le(body.get("pcm_s16le_base64"))
    verifier = get_verifier()
    verify_window: np.ndarray | None = None
    feed_pcm = np.array([], dtype=np.float32)

    with _streams_lock:
        entry = _streams.get(sid)
        if entry is None:
            raise KeyError("unknown or expired stream_id")
        entry["touched"] = time.monotonic()
        ctx = entry["context"]
        state = entry["state"]
        speech = has_speech_energy(pcm)
        if not speech:
            if pcm.size > 0:
                entry["pre_roll"] = np.concatenate([entry["pre_roll"], pcm])[-PRE_ROLL_SAMPLES:]
            if not entry["has_speech"]:
                return {"text": "", "stable_text": "", "language": ""}
            entry["silent_chunks"] += 1
            if entry["silent_chunks"] > MAX_TRAILING_SILENT_CHUNKS or not entry["speaker_ok"]:
                return stream_result(state, ctx)
            feed_pcm = pcm
        else:
            resumed = entry["silent_chunks"] > MAX_TRAILING_SILENT_CHUNKS
            entry["silent_chunks"] = 0
            if (not entry["has_speech"] or resumed) and entry["pre_roll"].size > 0:
                pcm = np.concatenate([entry["pre_roll"], pcm])
                entry["pre_roll"] = np.array([], dtype=np.float32)
            if verifier.enabled() and (not entry["speaker_ok"] or resumed):
                entry["speaker_ok"] = False
                entry["speaker_buf"] = np.concatenate([entry["speaker_buf"], pcm])
                if entry["speaker_buf"].size >= SPEAKER_VERIFY_SAMPLES:
                    verify_window = entry["speaker_buf"][-SPEAKER_WINDOW_SAMPLES:].copy()
            else:
                entry["has_speech"] = True
                feed_pcm = pcm

    if verify_window is not None:
        sim = verifier.similarity(verify_window)
        sys.stderr.write(f"overlord-voice: speaker sim={sim:+.3f} (threshold={verifier.threshold:.2f})\n")
        with _streams_lock:
            entry = _streams.get(sid)
            if entry is None:
                return {"text": "", "stable_text": "", "language": ""}
            if sim >= verifier.threshold:
                entry["speaker_ok"] = True
                entry["has_speech"] = True
                feed_pcm = entry["speaker_buf"]
                entry["speaker_buf"] = np.array([], dtype=np.float32)
            else:
                # Silently discard non-owner speech; keep a short tail in case owner starts speaking next.
                entry["speaker_buf"] = entry["speaker_buf"][-PRE_ROLL_SAMPLES:]
                return stream_result(entry["state"], ctx)

    if feed_pcm.size > 0:
        with _infer_lock:
            state = get_session().feed_audio(feed_pcm, state)
        with _streams_lock:
            if sid in _streams:
                _streams[sid]["state"] = state
                _streams[sid]["touched"] = time.monotonic()
    return stream_result(state, ctx)


def stream_finish(body: dict) -> dict:
    sid = body.get("stream_id")
    if not isinstance(sid, str) or not sid:
        raise ValueError("missing stream_id")
    pcm = decode_pcm_s16le(body.get("pcm_s16le_base64"))
    verifier = get_verifier()
    with _streams_lock:
        entry = _streams.pop(sid, None)
    if entry is None:
        raise KeyError("unknown or expired stream_id")
    ctx = entry["context"]
    state = entry["state"]
    feed_pcm = np.array([], dtype=np.float32)

    if verifier.enabled() and not entry["speaker_ok"]:
        pending = np.concatenate([entry["speaker_buf"], pcm]) if pcm.size > 0 else entry["speaker_buf"]
        if pending.size >= SPEAKER_MIN_FINISH_SAMPLES and has_speech_energy(pending):
            sim = verifier.similarity(pending[-SPEAKER_WINDOW_SAMPLES:])
            eff_thresh = verifier.threshold - 0.06 if pending.size < SPEAKER_VERIFY_SAMPLES else verifier.threshold
            sys.stderr.write(f"overlord-voice: finish speaker sim={sim:+.3f} (threshold={eff_thresh:.2f})\n")
            if sim >= eff_thresh:
                entry["has_speech"] = True
                feed_pcm = pending
    else:
        if not entry["has_speech"] and has_speech_energy(pcm):
            entry["has_speech"] = True
            feed_pcm = np.concatenate([entry["pre_roll"], pcm]) if entry["pre_roll"].size > 0 else pcm
        elif entry["has_speech"] and (entry["silent_chunks"] <= MAX_TRAILING_SILENT_CHUNKS or has_speech_energy(pcm)):
            feed_pcm = pcm

    if not entry["has_speech"]:
        return {"text": "", "stable_text": "", "language": "", "model": _model_id, "elapsed_ms": 0}

    started = time.monotonic()
    with _infer_lock:
        sess = get_session()
        if feed_pcm.size > 0:
            state = sess.feed_audio(feed_pcm, state)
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


def speaker_enroll(body: dict) -> dict:
    pcm = decode_pcm_s16le(body.get("pcm_s16le_base64"))
    label = body.get("label") if isinstance(body.get("label"), str) else ""
    return get_verifier().enroll(pcm, label=label, wanted_id=body.get("id"))


def speaker_rename(body: dict) -> dict:
    sample_id = body.get("id")
    label = body.get("label") if isinstance(body.get("label"), str) else ""
    if not isinstance(sample_id, str) or not sample_id:
        raise ValueError("missing id")
    return get_verifier().rename(sample_id, label)


def speaker_delete(body: dict) -> dict:
    sample_id = body.get("id")
    if not isinstance(sample_id, str) or not sample_id:
        raise ValueError("missing id")
    return get_verifier().delete(sample_id)


def speaker_clear(_body: dict) -> dict:
    return get_verifier().clear()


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
        "text": strip_context_echo(result.text or "", context),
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
    "/speaker/enroll": speaker_enroll,
    "/speaker/rename": speaker_rename,
    "/speaker/delete": speaker_delete,
    "/speaker/clear": speaker_clear,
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
        path = self.path.split("?", 1)[0]
        if path == "/health":
            self.send_json(
                200,
                {
                    "ok": True,
                    "model": _model_id,
                    "loaded": _session is not None,
                    "streaming": True,
                    "speaker": get_verifier().enabled(),
                },
            )
            return
        if path == "/speaker/status":
            self.send_json(200, get_verifier().status())
            return
        if path == "/speaker/sample":
            from urllib.parse import parse_qs, urlsplit

            sid = (parse_qs(urlsplit(self.path).query).get("id") or [""])[0]
            try:
                wav = get_verifier().sample_wav_bytes(sid)
            except KeyError:
                self.send_json(404, {"error": "sample not found"})
                return
            except ValueError as exc:
                self.send_json(400, {"error": str(exc)})
                return
            self.send_response(200)
            self.send_header("Content-Type", "audio/wav")
            self.send_header("Content-Length", str(len(wav)))
            self.end_headers()
            self.wfile.write(wav)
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
    global _model_id, _verifier
    default_speaker = Path(os.environ.get("OVERLORD_VOICE_SPEAKER_DIR", Path(__file__).resolve().parent / "speaker"))
    default_thresh = float(os.environ.get("OVERLORD_VOICE_SPEAKER_THRESHOLD", "0.25"))
    parser = argparse.ArgumentParser(description="Overlord local Qwen3-ASR (MLX) voice server")
    parser.add_argument("--listen", default="", help="host:port shorthand (overrides --host/--port)")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=7379)
    parser.add_argument("--model", default=os.environ.get("OVERLORD_VOICE_MODEL", "Qwen/Qwen3-ASR-1.7B"))
    parser.add_argument("--speaker-dir", default=str(default_speaker))
    parser.add_argument("--speaker-threshold", type=float, default=default_thresh)
    parser.add_argument("--preload", action="store_true", help="Load model weights at startup")
    args = parser.parse_args()
    host, port = args.host, args.port
    if args.listen and ":" in args.listen:
        host, port_str = args.listen.rsplit(":", 1)
        port = int(port_str)
    _model_id = args.model
    _verifier = SpeakerVerifier(Path(args.speaker_dir), args.speaker_threshold)
    _verifier.load_if_present()
    if args.preload:
        sys.stderr.write(f"overlord-voice: preloading {_model_id}...\n")
        get_session()
    server = ThreadingHTTPServer((host, port), Handler)
    sys.stderr.write(f"overlord-voice: listening on http://{host}:{port} (model={_model_id})\n")
    server.serve_forever()


if __name__ == "__main__":
    main()
