# /// script
# requires-python = ">=3.10"
# dependencies = ["faster-whisper>=1.1", "numpy"]
# ///
"""Ozen transcription worker (#216): runs Whisper for a recorder on the same local network.

    OZEN_WORKER_KEY=<shared key> uv run worker/ozen_worker.py [--port 8790] [--device cpu|cuda]

The recorder's worker.json names this worker and the same key (README, "Transcribe on another computer"). It runs
ivrit.ai's Hebrew large-v3-turbo, the model the recorder uses for Hebrew, with the recorder's decoding (greedy,
temperature fallback, no conditioning on earlier windows, the same noise filter). Clips it hears as another language
get 422 and the recorder decodes them itself. Only private (LAN) addresses and the right key are served.
"""
import argparse, hmac, ipaddress, json, os, sys, time, urllib.parse
from http.server import BaseHTTPRequestHandler, HTTPServer
import numpy as np
from faster_whisper import WhisperModel

SR = 16000
MODEL = "ivrit-ai/whisper-large-v3-turbo-ct2"


def decode(model, clip, prompt, lang):
    """(text, lang) as the recorder's src/whisper.rs decode, or None for a clip in a language this worker doesn't run."""
    segments, info = model.transcribe(
        clip,
        language=None if len(clip) >= 1.5 * SR else lang,  # detected over the clip's first window, like the recorder
        beam_size=1,
        temperature=[0.0, 0.2, 0.4, 0.6, 0.8, 1.0],
        compression_ratio_threshold=2.4,
        log_prob_threshold=-1.0,
        no_speech_threshold=0.6,
        condition_on_previous_text=False,
        initial_prompt=prompt,
        vad_filter=False,
    )
    if info.language != "he":
        return None
    keep = [s.text.strip() for s in segments if s.no_speech_prob < 0.5 and s.avg_logprob > -0.8 and s.compression_ratio < 2.4]
    return " ".join(keep).strip(), info.language


class Handler(BaseHTTPRequestHandler):
    def answer(self, status, body=b""):
        self.send_response(status)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        url = urllib.parse.urlsplit(self.path)
        if not ipaddress.ip_address(self.client_address[0]).is_private:
            return self.answer(403, b"not on this worker's local network: connect this Mac to the same network as the worker")
        given = self.headers.get("x-ozen-key", "").encode("utf-8")  # compare_digest needs bytes: non-ASCII keys must not raise
        if not hmac.compare_digest(given, self.server.key.encode("utf-8")):
            return self.answer(403, b"your key is wrong: the key in worker.json must match the key the worker was started with")
        if url.path != "/decode":
            return self.answer(404, b"the address in worker.json is not an Ozen worker: check the port in worker.json")
        try:
            length = int(self.headers.get("content-length", ""))
        except ValueError:
            length = -1
        if length < 0:
            return self.answer(411, b"the clip could not be sent: this is an Ozen bug; update Ozen. This Mac decodes it instead")
        if length == 0:
            return self.answer(400, b"this Mac sent an empty clip: this is an Ozen bug; update Ozen. This Mac decodes it instead")
        q = dict(urllib.parse.parse_qsl(url.query))
        raw = self.rfile.read(length)
        if len(raw) != length or len(raw) % 4:  # a cut-off body is not a clip
            return self.answer(400, b"the clip is incomplete: this is an Ozen bug; update Ozen. This Mac decodes it instead")
        clip = np.frombuffer(raw, "<f4")
        t = time.time()
        try:
            r = decode(self.server.model, clip, q.get("prompt", ""), q.get("lang", "he"))
        except Exception as e:  # keep the server up; the recorder decodes this clip itself
            print(f"decode failed for a {len(clip) / SR:.1f}s clip: {e!r}", file=sys.stderr, flush=True)
            return self.answer(500, b"the worker failed on this clip: check the worker's window for the error. This Mac decodes it instead")
        print(f"{len(clip) / SR:.1f}s clip in {time.time() - t:.1f}s: {'declined' if r is None else r[1]}", flush=True)
        if r is None:
            return self.answer(422)
        self.answer(200, json.dumps({"text": r[0], "lang": r[1]}, ensure_ascii=False).encode())

    def log_message(self, *a):
        pass


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--host", default="0.0.0.0")
    p.add_argument("--port", type=int, default=8790)
    p.add_argument("--device", default="cpu")
    p.add_argument("--threads", type=int, default=0, help="CPU threads, 0 = all")
    a = p.parse_args()
    key = os.environ.get("OZEN_WORKER_KEY", "")
    if not key:
        sys.exit("set OZEN_WORKER_KEY to the key in the recorder's worker.json")
    s = HTTPServer((a.host, a.port), Handler)
    s.key = key
    s.model = WhisperModel(MODEL, device=a.device, compute_type="int8" if a.device == "cpu" else "int8_float16", cpu_threads=a.threads)
    print(f"ozen worker on {a.host}:{a.port} ({a.device})", flush=True)
    s.serve_forever()


if __name__ == "__main__":
    main()
