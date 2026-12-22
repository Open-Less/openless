"""OpenLess-owned TextStream adapter: PCM in, Draft/Finalized snapshots out.

Streaming settings follow TextStream (199-biotechnologies/textstream-asr,
revision cacf67acadbd90789b631d9ee8f2e76f1a6cd7c2, MIT). Unlike its standalone
server, this module NEVER opens a microphone, downloads models, opens a browser
or writes into ~/Documents. OpenLess owns capture, history and process lifetime.
Only run() imports native inference libraries, after explicit recording starts.
"""

from __future__ import annotations

import argparse
import base64
import contextlib
import errno
import json
import math
import os
import queue
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlparse

MAX_LINE = 1_000_000
MAX_AUDIO_BYTES = 32_000 * 600


def metal_memory_limits(memory_bytes: int, recommended_bytes: int) -> tuple[int, int]:
    """Reserve RAM for the host; MLX's memory limit is a guideline, not an OS quota."""
    if memory_bytes <= 0 or recommended_bytes <= 0:
        raise ValueError("Metal memory information is unavailable")
    # MLX defaults to 1.5x the recommended working set and retains freed buffers
    # up to that same limit. That is inappropriate beside a live recorder/UI.
    memory_limit = min(4 * 1024**3, memory_bytes // 3, recommended_bytes)
    cache_limit = min(128 * 1024**2, memory_limit // 16)
    return memory_limit, cache_limit


class CpuBudget:
    """Cooperative CPU-seconds budget; GPU wait is not charged as CPU work."""

    def __init__(self, cores: float) -> None:
        if not math.isfinite(cores) or not 0 < cores <= (os.cpu_count() or 1):
            raise ValueError("invalid CPU budget")
        self.cores = cores
        self.cpu_start = time.process_time()
        self.wall_start = time.monotonic()

    def reset(self) -> None:
        """Start a fresh window after model loading without throttling startup."""
        self.cpu_start = time.process_time()
        self.wall_start = time.monotonic()

    def checkpoint(self) -> None:
        """Yield between decoder steps without suspending OpenLess capture/UI."""
        debt = max(
            0.0,
            (time.process_time() - self.cpu_start) / self.cores
            - (time.monotonic() - self.wall_start),
        )
        resume = time.monotonic() + debt
        while True:
            remaining = resume - time.monotonic()
            if remaining <= 0:
                break
            time.sleep(min(remaining, 0.05))
        # Watchdog/SSE CPU during the wait must not create an endless debt loop.
        self.cpu_start = time.process_time()
        self.wall_start = time.monotonic()


def configure_cpu_threads() -> float:
    """Set native-library limits before NumPy/MLX/VAD are imported."""
    cores = float(os.environ.get("OPENLESS_CPU_BUDGET_CORES", "1"))
    if not math.isfinite(cores) or not 0 < cores <= (os.cpu_count() or 1):
        raise ValueError("invalid CPU budget")
    cores = min(cores, 2.0)
    threads = str(max(1, min(2, math.floor(cores))))
    for name in (
        "OMP_NUM_THREADS",
        "OPENBLAS_NUM_THREADS",
        "MKL_NUM_THREADS",
        "VECLIB_MAXIMUM_THREADS",
        "NUMEXPR_NUM_THREADS",
    ):
        os.environ[name] = threads
    os.environ["TOKENIZERS_PARALLELISM"] = "false"
    return cores


class Snapshots:
    """Whole snapshots, not append-only deltas: drafts can shrink or be replaced."""

    def __init__(self):
        self.finalized = ""
        self.draft = ""
        self.sequence = 0

    def update(self, finalized: str, full: str, terminal: bool = False) -> dict:
        # A decoder may revise its tail during accuracy-mode finalization. The
        # final result is authoritative; drafts are never silently promoted by us.
        if terminal:
            finalized = full
        if not full.startswith(finalized):
            # A decode may rewrite text that an earlier snapshot reported as
            # stable (script or normalisation flips). The protocol carries whole
            # previews, and the terminal snapshot is authoritative, so keep the
            # authoritative text and re-commit only the prefix both agree on
            # instead of failing the whole transcription.
            agreed = 0
            for previous, current in zip(finalized, full):
                if previous != current:
                    break
                agreed += 1
            finalized = finalized[:agreed]
        self.finalized, self.draft = finalized, full[len(finalized) :]
        self.sequence += 1
        return {
            "type": "final" if terminal else "stream",
            "sequence": self.sequence,
            "finalized": self.finalized,
            "draft": self.draft,
        }


class Broadcast:
    def __init__(self):
        self.lock = threading.Lock()
        self.clients: list[queue.Queue] = []
        self.latest = None
        self.closed = threading.Event()

    def publish(self, event):
        # Public SSE stays compatible with TextStream's type=stream snapshots.
        # The private stdout protocol additionally distinguishes terminal output.
        if event.get("type") == "final":
            event = {**event, "type": "stream", "done": True}
        with self.lock:
            self.latest = event
            for client in self.clients:
                try:
                    client.put_nowait(event)
                except queue.Full:
                    with contextlib.suppress(queue.Empty):
                        client.get_nowait()
                    with contextlib.suppress(queue.Full):
                        client.put_nowait(event)

    def subscribe(self):
        with self.lock:
            if len(self.clients) >= 16:
                return None
            client = queue.Queue(maxsize=1)
            self.clients.append(client)
            if self.latest is not None:
                client.put_nowait(self.latest)
            return client

    def unsubscribe(self, client):
        with self.lock:
            if client in self.clients:
                self.clients.remove(client)


class _SseServer(ThreadingHTTPServer):
    def handle_error(self, _request, _client_address):
        # Never dump request or socket tracebacks from the optional SSE sidecar.
        pass


def _sse_status(status: str, reason: str | None = None) -> dict[str, str]:
    info = {"status": status}
    if reason is not None:
        info["reason"] = reason
    return info


def _classify_sse_error(exc: BaseException) -> str:
    if isinstance(exc, OSError):
        if exc.errno == errno.EADDRINUSE:
            return "port_in_use"
        if exc.errno in (errno.EACCES, errno.EPERM):
            return "permission_denied"
        return "bind_failed"
    if isinstance(exc, (ValueError, OverflowError)):
        return "invalid_port"
    return "init_failed"


def start_optional_sse(port: int | None):
    if port is None:
        return None, None, _sse_status("disabled")
    if isinstance(port, bool) or not isinstance(port, int) or not (0 <= port <= 65535):
        return None, None, _sse_status("unavailable", "invalid_port")
    try:
        events = Broadcast()
        server = sse_server(events, port)
    except Exception as exc:  # noqa: BLE001
        return None, None, _sse_status("unavailable", _classify_sse_error(exc))
    return events, server, _sse_status("listening")


def sse_server(events: Broadcast, port: int):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            # Loopback bind + Host/Origin checks prevent LAN access and browser
            # DNS rebinding. CLI/local apps (no Origin) may subscribe explicitly.
            host = self.headers.get("Host", "").split(":")[0]
            origin = self.headers.get("Origin")
            if host not in ("localhost", "127.0.0.1") or (
                origin and urlparse(origin).hostname not in ("localhost", "127.0.0.1")
            ):
                self.send_error(403)
                return
            if self.path != "/stream":
                self.send_error(404)
                return
            client = events.subscribe()
            if client is None:
                self.send_error(429)
                return
            try:
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream; charset=utf-8")
                self.send_header("Cache-Control", "no-store")
                if origin:
                    self.send_header("Access-Control-Allow-Origin", origin)
                    self.send_header("Vary", "Origin")
                self.end_headers()
                while True:
                    try:
                        event = client.get(timeout=0.5)
                    except queue.Empty:
                        if events.closed.is_set():
                            break
                        continue
                    self.wfile.write(
                        (
                            "data: " + json.dumps(event, ensure_ascii=False) + "\n\n"
                        ).encode()
                    )
                    self.wfile.flush()
                    if event.get("done"):
                        break
            except (BrokenPipeError, ConnectionResetError, OSError):
                pass
            finally:
                events.unsubscribe(client)

        def log_message(self, *_args):
            pass

    server = _SseServer(("127.0.0.1", port), Handler)
    server.daemon_threads = True
    try:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
    except Exception:
        with contextlib.suppress(Exception):
            server.server_close()
        raise
    return server


def parent_watch(parent: int):
    while True:
        if os.getppid() != parent:
            os._exit(0)  # Parent crashed: never leave MLX/SSE running unattended.
        time.sleep(1)


class GPUStartupError(RuntimeError):
    """The parent can safely start a clean CPU worker before sending PCM."""


def load_session(mx, model_dir: Path, device: str):
    use_gpu = device != "cpu" and mx.metal.is_available()
    try:
        mx.set_default_device(mx.gpu if use_gpu else mx.cpu)
        if use_gpu:
            info = mx.device_info()
            memory_limit, cache_limit = metal_memory_limits(
                int(info["memory_size"]),
                int(info["max_recommended_working_set_size"]),
            )
            mx.set_memory_limit(memory_limit)
            mx.set_cache_limit(cache_limit)

        from mlx_qwen3_asr import Session

        session = Session(model=str(model_dir))
        state = session.init_streaming(
            chunk_size_sec=2.0,
            max_context_sec=30.0,
            sample_rate=16000,
            unfixed_chunk_num=2,
            unfixed_token_num=5,
            language=None,
            finalization_mode="accuracy",
        )
        mx.clear_cache()
        return session, state, "gpu" if use_gpu else "cpu"
    except (RuntimeError, MemoryError, ValueError, KeyError) as error:
        if use_gpu:
            raise GPUStartupError("TextStream GPU initialization failed") from error
        raise


def run(model_dir: Path, port: int | None, parent: int, device: str = "auto"):
    if (
        not (model_dir / "model.safetensors").is_file()
        or not (model_dir / "config.json").is_file()
    ):
        raise ValueError("model files are missing; enable/download explicitly first")
    # Offline is mandatory even if the parent environment was misconfigured.
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TRANSFORMERS_OFFLINE"] = "1"
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    budget = CpuBudget(configure_cpu_threads())
    # This is the dedicated worker, never the GUI/audio process. Lowering its
    # priority lets foreground work win even during one indivisible native call.
    os.nice(10)
    threading.Thread(target=parent_watch, args=(parent,), daemon=True).start()
    # Attempt optional SSE before native imports, but never block or redirect
    # local dictation when the contract port is occupied or SSE is unhealthy.
    events, server, sse_info = start_optional_sse(port)
    sse_active = server is not None and events is not None
    pending_sse_status = None
    output = sys.stdout

    def emit(event):
        nonlocal sse_active, pending_sse_status
        payload = event
        if pending_sse_status is not None and event["type"] in ("stream", "final"):
            payload = {**event, "sse": pending_sse_status}
            pending_sse_status = None
        output.write(json.dumps(payload, ensure_ascii=False) + "\n")
        output.flush()
        if sse_active and event["type"] in ("stream", "final"):
            try:
                events.publish(event)
            except Exception:  # noqa: BLE001
                sse_active = False
                pending_sse_status = _sse_status("unavailable", "publish_failed")

    try:
        with contextlib.redirect_stdout(sys.stderr):
            import mlx.core as mx

            import numpy as np
            from silero_vad_lite import SileroVAD

            session, state, selected = load_session(mx, model_dir, device)
            vad = SileroVAD(16000)
        budget.reset()
        emit({"type": "ready", "protocol": 1, "device": selected, "sse": sse_info})
        snapshots = Snapshots()
        pending = bytearray()
        total = 0
        heard_speech = False

        def feed(raw):
            nonlocal state, heard_speech
            audio = np.frombuffer(raw, dtype="<i2").astype(np.float32) / 32768.0
            if not heard_speech:
                for start in range(0, len(audio) - 511, 512):
                    frame = np.ascontiguousarray(audio[start : start + 512])
                    if vad.process(memoryview(frame.data)) >= 0.4:
                        heard_speech = True
                        break
            # Once speech starts, keep silence for the decoder's own endpointing.
            if heard_speech:
                with contextlib.redirect_stdout(sys.stderr):
                    state = session.feed_audio(audio, state)
                    # Release dead allocations as the rolling window grows;
                    # live model weights/KV state remain owned by the session.
                    mx.clear_cache()
                budget.checkpoint()
                emit(snapshots.update(state.stable_text, state.text))

        while True:
            line = sys.stdin.buffer.readline(MAX_LINE + 1)
            if not line:
                return  # EOF/cancel is NOT a successful finalization.
            if len(line) > MAX_LINE:
                raise ValueError("oversized PCM request")
            request = json.loads(line)
            if request.get("type") == "audio":
                raw = base64.b64decode(request["pcm"], validate=True)
                total += len(raw)
                if len(raw) % 2 or total > MAX_AUDIO_BYTES:
                    raise ValueError("invalid PCM or recording exceeds ten minutes")
                pending.extend(raw)
                while len(pending) >= 64_000:
                    feed(bytes(pending[:64_000]))
                    del pending[:64_000]
            elif request.get("type") == "finish":
                if pending:
                    feed(bytes(pending))
                if heard_speech:
                    with contextlib.redirect_stdout(sys.stderr):
                        state = session.finish_streaming(state)
                        mx.clear_cache()
                    budget.checkpoint()
                    # finish_streaming's completed text, not our last draft.
                    emit(snapshots.update(state.stable_text, state.text, terminal=True))
                else:
                    emit(snapshots.update("", "", terminal=True))
                return
            else:
                raise ValueError("unknown worker request")
    finally:
        if events is not None:
            with contextlib.suppress(Exception):
                events.closed.set()
        if server is not None:
            with contextlib.suppress(Exception):
                server.shutdown()
            with contextlib.suppress(Exception):
                deadline = time.monotonic() + 2
                while events is not None and events.clients and time.monotonic() < deadline:
                    time.sleep(0.01)
            with contextlib.suppress(Exception):
                server.server_close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model-dir", required=True, type=Path)
    parser.add_argument("--parent", required=True, type=int)
    parser.add_argument("--device", choices=("auto", "cpu"), default="auto")
    # Host owns the default subscriber port contract (protocol::DEFAULT_SSE_PORT).
    parser.add_argument("--port", type=int, default=None)
    args = parser.parse_args()
    try:
        run(args.model_dir, args.port, args.parent, args.device)
    except GPUStartupError as error:
        print(json.dumps({"type": "error", "message": str(error), "retry_cpu": True}), flush=True)
        return 1
    except Exception as error:  # noqa: BLE001
        # Native-library failures must cross IPC as structured protocol errors.
        print(json.dumps({"type": "error", "message": str(error)}), flush=True)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
