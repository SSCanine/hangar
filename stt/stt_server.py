"""Hangar speech-to-text: faster-whisper on the CPU, OpenAI-style endpoint plus a live mic.

POST /v1/audio/transcriptions   multipart field "file"  ->  {"text": "..."}
GET  /health                    ->  {"ok": true, "model": "small", "loaded": bool, "live": {...}}

Live mic (the voice hotkey; Hangar's Rust side drives it, see src-tauri/src/voice.rs):
POST /listen/start   {"mic": "USB Mic", "hotwords": "Hangar, ...",
                      "vocab": ["ComfyUI"], "fixes": [["comfy you eye", "ComfyUI"]]}
GET  /listen/state   ->  {"listening", "seconds", "level", "heard", "silence_ms", "text"}
POST /listen/stop    {"tail_ms": 300} ->  {"text", "live_text", "seconds", "decode_s"}
                     (accurate final pass; tail_ms keeps the mic open that much longer, for the
                     word still being said as the key comes up)
POST /listen/cancel
GET  /listen/devices ->  input device names

Live text comes from a fast model (base.en) re-reading the not-yet-settled tail every
~0.4 s; settled sentences are kept so the tail stays short. The final text is a second,
more accurate pass (small.en) over the whole clip. Both are fed the hotwords, so names
come out spelled right. Then `snap()` fixes what the hint can't: a vocabulary name heard
split, merged or in the wrong case ("comfy UI") becomes the name, and the user's own
"heard => meant" fixes are applied.

CPU only on purpose (int8): it never touches the GPU, so it can't fight a render or a game.
Run with: python stt_server.py [--port 3621] [--model small]
Needs: pip install faster-whisper fastapi uvicorn python-multipart numpy sounddevice
(numpy and sounddevice only for the live mic).
"""

import argparse
import os
import re
import tempfile
import threading
import time

import uvicorn
from fastapi import Body, FastAPI, File, Form, HTTPException, Response, UploadFile

parser = argparse.ArgumentParser()
parser.add_argument("--port", type=int, default=int(os.getenv("PORT", "3621")))
parser.add_argument("--model", default=os.getenv("HANGAR_STT_MODEL", "small"))
parser.add_argument("--live-model", default=os.getenv("HANGAR_STT_LIVE_MODEL", "base.en"))
parser.add_argument("--final-model", default=os.getenv("HANGAR_STT_FINAL_MODEL", "small.en"))
parser.add_argument("--threads", type=int, default=6)
args, _ = parser.parse_known_args()

app = FastAPI(title="Hangar STT")
RATE = 16000


def unthrottle():
    """Opt out of Windows power throttling (EcoQoS).

    Hangar starts this server with no window, so Windows can treat it as background work
    and slow it down to save power, which makes the mic feel laggy. Ask for full speed.
    Does nothing on other systems or older Windows.
    """
    if os.name != "nt":
        return
    try:
        import ctypes
        from ctypes import wintypes

        class PowerThrottlingState(ctypes.Structure):
            _fields_ = [("Version", wintypes.ULONG), ("ControlMask", wintypes.ULONG), ("StateMask", wintypes.ULONG)]

        EXECUTION_SPEED, IGNORE_TIMER_RESOLUTION = 0x1, 0x4
        # Control both flags, set neither: "never throttle this process".
        state = PowerThrottlingState(1, EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION, 0)
        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        k32.GetCurrentProcess.restype = wintypes.HANDLE
        k32.SetProcessInformation.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
        k32.SetProcessInformation(k32.GetCurrentProcess(), 4, ctypes.byref(state), ctypes.sizeof(state))  # 4 = ProcessPowerThrottling
    except Exception:
        pass  # Never stop the server over this.


_models: dict = {}
_model_lock = threading.Lock()


def load(name: str, threads: int | None = None):
    with _model_lock:
        if name not in _models:
            from faster_whisper import WhisperModel

            _models[name] = WhisperModel(name, device="cpu", compute_type="int8", cpu_threads=threads or args.threads)
        return _models[name]


def model():
    return load(args.model)


@app.get("/health")
def health():
    return {"ok": True, "model": args.model, "loaded": args.model in _models, "live": {
        "live_model": args.live_model, "final_model": args.final_model,
        "ready": args.live_model in _models and args.final_model in _models,
        "listening": live.listening,
        "audio": True,  # hands over a recording's sound (/listen/audio)
        "vocab": True,  # knows "vocab"/"fixes"/"tail_ms"; Hangar restarts a server without it
    }}


@app.post("/v1/audio/transcriptions")
def transcribe(file: UploadFile = File(...), language: str | None = Form(None), model_name: str | None = Form(None, alias="model")):
    suffix = os.path.splitext(file.filename or "clip.webm")[1] or ".webm"
    fd, path = tempfile.mkstemp(suffix=suffix)
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(file.file.read())
        t0 = time.time()
        segments, info = model().transcribe(path, language=language or None, vad_filter=True, beam_size=1)
        text = " ".join(s.text.strip() for s in segments).strip()
        return {"text": text, "language": info.language, "seconds": round(time.time() - t0, 2)}
    except Exception as e:  # surface decode/model errors to the caller
        raise HTTPException(status_code=500, detail=f"Transcription failed: {e}") from e
    finally:
        try:
            os.remove(path)
        except OSError:
            pass


# ---------------------------------------------------------------- live mic


def input_devices():
    """(index, name, rate) of WASAPI inputs; WASAPI names are the full ones Windows shows."""
    import sounddevice as sd

    apis = sd.query_hostapis()
    wasapi = next((i for i, a in enumerate(apis) if "WASAPI" in a["name"]), None)
    out = []
    for i, d in enumerate(sd.query_devices()):
        if d["max_input_channels"] > 0 and (wasapi is None or d["hostapi"] == wasapi):
            out.append((i, d["name"], int(d["default_samplerate"])))
    return out


def pick_device(want: str):
    """First input whose name contains `want` (case-insensitive); None = Windows default."""
    want = (want or "").strip().lower()
    if not want:
        return None
    for i, name, rate in input_devices():
        if want in name.lower():
            return i, name, rate
    return None


def to_16k(x, rate: int):
    import numpy as np

    if rate == RATE or len(x) == 0:
        return x
    if rate % RATE == 0:  # 48000 -> 16000: average each group of 3 (a cheap low-pass)
        k = rate // RATE
        n = len(x) // k * k
        return x[:n].reshape(-1, k).mean(axis=1)
    n = int(len(x) * RATE / rate)
    return np.interp(np.linspace(0, len(x) - 1, n), np.arange(len(x)), x).astype(np.float32)


class Live:
    """One live recording at a time. All fields are guarded by `lock`."""

    def __init__(self):
        self.lock = threading.Lock()
        self.listening = False
        self.stream = None
        self.gen = 0
        self.reset(RATE, "")

    def reset(self, rate: int, hotwords: str):
        self.rate = rate
        self.raw = []
        self.raw_len = 0
        self.hotwords = hotwords or None
        self.vocab: list[str] = []
        self.fixes: list = []
        self.committed = ""
        self.commit_at = 0  # samples at 16 kHz already settled into `committed`
        self.partial = ""
        self.decoded_len = 0
        self.level = 0.0
        self.rms_hist: list[float] = []
        self.voiced_blocks = 0
        self.heard = False
        self.started = time.time()
        self.last_voice = None
        self.device_name = ""
        self.take = ""

    # sounddevice callback thread
    def on_audio(self, indata, frames, t, status):
        import numpy as np

        x = indata[:, 0].copy() if indata.ndim > 1 else indata.copy()
        rms = float(np.sqrt(np.mean(x * x))) if len(x) else 0.0
        now = time.time()
        with self.lock:
            if not self.listening:
                return
            self.raw.append(x)
            self.raw_len += len(x)
            self.level = rms
            # Noise floor = the quiet end of what the mic has sent (10th percentile), so
            # talking from the very first moment still counts. Speech = clearly above it,
            # capped so a noisy room can't make normal speech "silent".
            self.rms_hist.append(rms)
            if len(self.rms_hist) > 2000:
                del self.rms_hist[:1000]
            floor = float(np.percentile(self.rms_hist, 10)) if len(self.rms_hist) >= 10 else 0.0
            thr = min(0.03, max(0.006, floor * 3.0))
            if rms > thr:
                self.voiced_blocks += 1
                self.last_voice = now
                if self.voiced_blocks >= 3:
                    self.heard = True
            else:
                self.voiced_blocks = 0

    def audio16(self):
        import numpy as np

        with self.lock:
            raw = np.concatenate(self.raw) if self.raw else np.zeros(0, np.float32)
            rate = self.rate
        return to_16k(raw.astype(np.float32), rate)

    def text(self) -> str:
        return snap((self.committed + " " + self.partial).strip(), self.vocab, self.fixes)

    def state(self) -> dict:
        with self.lock:
            now = time.time()
            return {
                "listening": self.listening,
                "seconds": round(now - self.started, 2) if self.listening else 0,
                "level": round(min(1.0, self.level * 8), 3),
                "heard": self.heard,
                "silence_ms": int((now - self.last_voice) * 1000) if self.last_voice else None,
                "text": self.text(),
                "device": self.device_name,
            }


live = Live()


_WORD = re.compile(r"[A-Za-z0-9][A-Za-z0-9.'\-]*")


def _key(s: str) -> str:
    return re.sub(r"[^a-z0-9]", "", s.lower().replace(" dot ", "."))


def snap(text: str, vocab: list[str] | None, fixes: list | None) -> str:
    """Spells vocabulary names the way they are written, then applies the user's fixes.

    A run of 1-3 words whose letters and digits equal a name's ("comfy UI" / "ComfyUI",
    "Notepadplus" / "Notepad Plus", "example dot com" / "example.com") is replaced by the
    name. Names shorter than 4 letters are skipped: too many ordinary words would match.
    """
    if not text:
        return text
    for heard, meant in fixes or []:
        heard, meant = str(heard).strip(), str(meant).strip()
        if heard:
            text = re.sub(r"(?<![\w.])" + re.escape(heard) + r"(?![\w])", meant, text, flags=re.I)
    names = {}
    for v in vocab or []:
        k = _key(v)
        if len(k) >= 4:
            names.setdefault(k, v.strip())
    if not names:
        return text
    words = list(_WORD.finditer(text))
    out, last, i = [], 0, 0
    while i < len(words):
        hit = None
        for n in (3, 2, 1):  # longest run first
            if i + n > len(words):
                continue
            span = text[words[i].start():words[i + n - 1].end()]
            # Only join words separated by spaces, hyphens or " dot ", never across a comma.
            if n > 1 and re.search(r"[,;:!?]", span):
                continue
            # A trailing sentence period isn't part of the name.
            k = _key(span[:-1] if span.endswith(".") else span)
            if k in names:
                hit = (n, names[k], span.endswith(".") and not names[k].endswith("."))
                break
        if hit:
            n, name, keep_dot = hit
            out.append(text[last:words[i].start()] + name + ("." if keep_dot else ""))
            last = words[i + n - 1].end()
            i += n
        else:
            i += 1
    out.append(text[last:])
    return "".join(out)


def decode(m, audio, hotwords, beam=1, vad=False):
    segs, _ = m.transcribe(
        audio, language="en", beam_size=beam, hotwords=hotwords, vad_filter=vad,
        condition_on_previous_text=False, without_timestamps=False,
    )
    return list(segs)


def live_worker(gen: int):
    """Re-reads the unsettled tail with the fast model while the mic is open."""
    fast = load(args.live_model, threads=4)
    while True:
        time.sleep(0.35)
        with live.lock:
            if not live.listening or live.gen != gen:
                return
            heard = live.heard
        if not heard:
            continue
        audio = live.audio16()
        if len(audio) - live.decoded_len < RATE * 0.3:
            continue
        tail = audio[live.commit_at:]
        if len(tail) < RATE * 0.5:
            continue
        try:
            segs = decode(fast, tail, live.hotwords)
        except Exception as e:  # keep listening; the final pass still runs
            print("live decode failed:", e, flush=True)
            continue
        tail_s = len(tail) / RATE
        keep = []
        # Long tail: settle every segment that ended well before the edge, so the
        # next pass only re-reads the last few seconds.
        if tail_s > 8 and len(segs) > 1:
            done = [s for s in segs[:-1] if s.end < tail_s - 1.5]
            if done:
                keep = done
        with live.lock:
            if live.gen != gen:
                return
            if keep:
                live.committed = (live.committed + " " + " ".join(s.text.strip() for s in keep)).strip()
                live.commit_at += int(keep[-1].end * RATE)
                segs = segs[len(keep):]
            live.partial = " ".join(s.text.strip() for s in segs).strip()
            live.decoded_len = len(audio)


@app.get("/listen/devices")
def listen_devices():
    return {"devices": [{"name": n, "rate": r} for _, n, r in input_devices()]}


@app.post("/listen/start")
def listen_start(body: dict = Body(default={})):
    import sounddevice as sd

    listen_cancel()
    found = pick_device(body.get("mic", ""))
    dev, name, rate = found if found else (None, "Windows default mic", RATE)
    with live.lock:
        live.reset(rate, body.get("hotwords", ""))
        live.vocab = [str(v) for v in body.get("vocab") or []]
        live.fixes = [f for f in body.get("fixes") or [] if isinstance(f, (list, tuple)) and len(f) == 2]
        live.device_name = name
        live.take = str(body.get("take") or "")
        live.gen += 1
        gen = live.gen
        live.listening = True
    try:
        stream = sd.InputStream(device=dev, channels=1, samplerate=rate, dtype="float32",
                                blocksize=int(rate * 0.03), callback=live.on_audio)
        stream.start()
    except Exception as e:
        with live.lock:
            live.listening = False
        raise HTTPException(status_code=500, detail=f"Couldn't open the mic ({name}): {e}") from e
    with live.lock:
        live.stream = stream
    threading.Thread(target=live_worker, args=(gen,), daemon=True).start()
    return {"ok": True, "device": name}


def close_stream():
    with live.lock:
        live.listening = False
        stream, live.stream = live.stream, None
    if stream is not None:
        try:
            stream.stop()
            stream.close()
        except Exception:
            pass


@app.get("/listen/state")
def listen_state():
    return live.state()


@app.post("/listen/cancel")
def listen_cancel():
    close_stream()
    with live.lock:
        live.gen += 1
    return {"ok": True}


@app.post("/listen/stop")
def listen_stop(body: dict = Body(default={})):
    # People let go of the key while the last word is still coming out: keep listening a
    # moment (hold-to-talk only; hands-free stops after silence anyway).
    tail = min(max(int(body.get("tail_ms") or 0), 0), 1000)
    if tail:
        time.sleep(tail / 1000)
    close_stream()
    with live.lock:
        live.gen += 1
        heard, live_text, hot = live.heard, live.text(), live.hotwords
        vocab, fixes = live.vocab, live.fixes
        seconds = round(time.time() - live.started, 2)
    audio = live.audio16()
    if not heard or len(audio) < RATE * 0.3:
        return {"text": "", "live_text": live_text, "seconds": seconds, "decode_s": 0}
    t0 = time.time()
    try:
        segs = decode(load(args.final_model), audio, hot, beam=5, vad=True)
        text = snap(" ".join(s.text.strip() for s in segs).strip(), vocab, fixes)
    except Exception as e:
        print("final decode failed:", e, flush=True)
        text = live_text
    return {"text": text or live_text, "live_text": live_text, "seconds": seconds, "decode_s": round(time.time() - t0, 2)}


@app.get("/listen/audio")
def listen_audio(take: str):
    """The sound of the recording that just ended, as a WAV file. Hangar keeps it with the words.
    Only for the recording `take` names: the next one may have begun."""
    import io
    import wave

    import numpy as np

    with live.lock:
        mine = bool(take) and live.take == take and not live.listening
    audio = live.audio16() if mine else []
    with live.lock:
        mine = mine and live.take == take
    if not mine or not len(audio):
        raise HTTPException(status_code=404, detail="That recording isn't here")
    out = io.BytesIO()
    with wave.open(out, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes((np.clip(audio, -1, 1) * 32767).astype("<i2").tobytes())
    return Response(out.getvalue(), media_type="audio/wav")


def warm_live():
    load(args.live_model, threads=4)
    load(args.final_model)


@app.post("/listen/warm")
def listen_warm():
    """Loads the two live-mic models in the background; /health says when they are ready.
    Only the voice hotkey asks for them, so the plain mic never pays for them."""
    threading.Thread(target=warm_live, daemon=True).start()
    return {"ok": True}


if __name__ == "__main__":
    unthrottle()
    # Load the model in the background so /health answers right away.
    threading.Thread(target=model, daemon=True).start()
    uvicorn.run(app, host="127.0.0.1", port=args.port, log_level="warning")
