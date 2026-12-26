"""Protocol/SSE tests: intentionally no model downloads, MLX imports or microphone."""

import base64
import errno
import importlib.util
import io
import json
import os
import socket
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from types import SimpleNamespace
from typing import ClassVar
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "openless_textstream_worker", Path(__file__).with_name("worker.py")
)
worker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(worker)


class FakeAudio(list):
    @property
    def data(self):
        return bytearray(len(self) * 4)

    def astype(self, _dtype):
        return self

    def __truediv__(self, _value):
        return self

    def __getitem__(self, key):
        result = super().__getitem__(key)
        return FakeAudio(result) if isinstance(key, slice) else result


class FakeSession:
    calls: ClassVar[list[tuple[object, ...]]] = []

    def __init__(self, model):
        self.calls.append(("load", model))

    def init_streaming(self, **kwargs):
        self.calls.append(("init", kwargs))
        return SimpleNamespace(stable_text="", text="")

    def feed_audio(self, _audio, _state):
        self.calls.append(("feed",))
        return SimpleNamespace(stable_text="你好", text="你好世")

    def finish_streaming(self, _state):
        self.calls.append(("finish",))
        return SimpleNamespace(stable_text="你好，世界。", text="你好，世界。")


class WorkerTests(unittest.TestCase):
    def test_import_does_not_initialize_inference_or_capture(self):
        self.assertNotIn("mlx.core", sys.modules)
        self.assertNotIn("sounddevice", sys.modules)
        self.assertNotIn("mlx_qwen3_asr", sys.modules)

    def test_cpu_budget_sleeps_for_cpu_work_but_not_gpu_wait(self) -> None:
        clock = {"wall": 0.0, "cpu": 0.0}

        def sleep(seconds: float) -> None:
            clock["wall"] += seconds

        with patch.object(
            worker.time, "process_time", lambda: clock["cpu"]
        ), patch.object(worker.time, "monotonic", lambda: clock["wall"]), patch.object(
            worker.time, "sleep", sleep
        ):
            budget = worker.CpuBudget(0.5)
            clock.update(cpu=0.5, wall=0.1)
            budget.checkpoint()
            self.assertAlmostEqual(clock["wall"], 1.0, places=3)
            clock["wall"] = 5.0  # GPU/IO wait is not charged as CPU work.
            budget.checkpoint()
            self.assertEqual(clock["wall"], 5.0)

    def test_background_cpu_during_wait_does_not_create_endless_debt(self) -> None:
        clock = {"wall": 0.0, "cpu": 0.0}

        def sleep(seconds: float) -> None:
            clock["wall"] += seconds
            clock["cpu"] += seconds * 2  # Other child threads are busy.
            self.assertLess(clock["wall"], 2.0, "inference must not wait forever")

        with patch.object(
            worker.time, "process_time", lambda: clock["cpu"]
        ), patch.object(worker.time, "monotonic", lambda: clock["wall"]), patch.object(
            worker.time, "sleep", sleep
        ):
            budget = worker.CpuBudget(0.5)
            clock.update(cpu=0.5, wall=0.1)
            budget.checkpoint()
            self.assertAlmostEqual(clock["wall"], 1.0, places=3)

    def test_cpu_budget_reset_clears_loading_debt_without_sleeping(self) -> None:
        clock = {"wall": 0.0, "cpu": 0.0}
        sleeps: list[float] = []

        with patch.object(
            worker.time, "process_time", lambda: clock["cpu"]
        ), patch.object(worker.time, "monotonic", lambda: clock["wall"]), patch.object(
            worker.time, "sleep", sleeps.append
        ):
            budget = worker.CpuBudget(0.5)
            clock.update(cpu=5.0, wall=0.2)
            budget.reset()
            self.assertEqual(sleeps, [])
            budget.checkpoint()
            self.assertEqual(sleeps, [])

    def test_model_load_does_not_sleep_before_ready(self) -> None:
        clock = {"wall": 0.0, "cpu": 0.0}
        sleeps: list[float] = []
        original_init = FakeSession.init_streaming
        original_feed = FakeSession.feed_audio
        checkpoints: list[str] = []

        def slow_init(self, **kwargs):
            clock["cpu"] += 4.0
            clock["wall"] += 0.2
            return original_init(self, **kwargs)

        def check_feed(self, audio, state):
            checkpoints.append("feed")
            return original_feed(self, audio, state)

        with patch.object(
            worker.time, "process_time", lambda: clock["cpu"]
        ), patch.object(worker.time, "monotonic", lambda: clock["wall"]), patch.object(
            worker.time, "sleep", sleeps.append
        ), patch.object(FakeSession, "init_streaming", slow_init), patch.object(
            FakeSession, "feed_audio", check_feed
        ):
            events = self.run_fake()
        self.assertEqual(
            [event["type"] for event in events], ["ready", "stream", "final"]
        )
        self.assertEqual(sleeps, [])
        self.assertEqual(checkpoints, ["feed"])

    def test_native_thread_limits_are_bounded_before_imports(self) -> None:
        with patch.dict(os.environ, {"OPENLESS_CPU_BUDGET_CORES": "0.5"}):
            self.assertEqual(worker.configure_cpu_threads(), 0.5)
            self.assertEqual(os.environ["OMP_NUM_THREADS"], "1")
            self.assertEqual(os.environ["VECLIB_MAXIMUM_THREADS"], "1")
            self.assertEqual(os.environ["TOKENIZERS_PARALLELISM"], "false")
        for value in ("nan", "inf", "0", "-1"):
            with patch.dict(
                os.environ, {"OPENLESS_CPU_BUDGET_CORES": value}
            ), self.assertRaises(ValueError):
                worker.configure_cpu_threads()

    def test_metal_memory_leaves_room_for_capture_and_bounds_free_cache(self) -> None:
        for gib in (4, 8, 16, 64):
            total = gib * 1024**3
            memory, cache = worker.metal_memory_limits(total, total * 3 // 4)
            self.assertLessEqual(memory, min(4 * 1024**3, total // 3))
            self.assertLessEqual(cache, 128 * 1024**2)
            self.assertGreater(cache, 0)
        with self.assertRaises(ValueError):
            worker.metal_memory_limits(0, 0)

    def test_cpu_capacity_is_capped_even_when_many_cores_are_idle(self) -> None:
        with patch.object(os, "cpu_count", return_value=16), patch.dict(
            os.environ, {"OPENLESS_CPU_BUDGET_CORES": "12"}
        ):
            self.assertEqual(worker.configure_cpu_threads(), 2.0)
            self.assertEqual(os.environ["OMP_NUM_THREADS"], "2")

    def test_draft_is_revisable_and_final_comes_from_decoder(self):
        snapshots = worker.Snapshots()
        self.assertEqual(snapshots.update("你", "你好吗")["draft"], "好吗")
        self.assertEqual(snapshots.update("你", "你好")["draft"], "好")
        self.assertEqual(snapshots.update("你好", "你好")["draft"], "")
        final = snapshots.update("你好", "你好！", terminal=True)
        self.assertEqual((final["finalized"], final["draft"]), ("你好！", ""))
        # A rewritten decode must re-commit only the agreed prefix instead of
        # failing: audio is already captured and the terminal text wins.
        recovered = snapshots.update("cannot match", "different")
        self.assertEqual(recovered["finalized"], "")
        self.assertEqual(recovered["finalized"] + recovered["draft"], "different")
        partial = snapshots.update("我们去了Co", "我们去了科蒂纳。")
        self.assertEqual(
            (partial["finalized"], partial["draft"]), ("我们去了", "科蒂纳。")
        )
        self.assertNotEqual(snapshots.sequence, 0)

    def _fake_inference_modules(self, gpu_available=True):
        FakeSession.calls = []
        mlx_core = SimpleNamespace(
            metal=SimpleNamespace(is_available=lambda: gpu_available),
            cpu="cpu",
            device_info=lambda: {
                "memory_size": 16 * 1024**3,
                "max_recommended_working_set_size": 12 * 1024**3,
            },
            set_memory_limit=lambda limit: FakeSession.calls.append(
                ("memory_limit", limit)
            ),
            set_cache_limit=lambda limit: FakeSession.calls.append(
                ("cache_limit", limit)
            ),
            clear_cache=lambda: FakeSession.calls.append(("clear_cache",)),
            gpu="gpu",
            set_default_device=lambda device: FakeSession.calls.append(
                ("device", device)
            ),
        )
        return {
            "mlx": SimpleNamespace(__path__=[], core=mlx_core),
            "mlx.core": mlx_core,
            "numpy": SimpleNamespace(
                frombuffer=lambda raw, dtype: FakeAudio([0] * (len(raw) // 2)),
                float32=object(),
                ascontiguousarray=lambda audio: audio,
            ),
            "mlx_qwen3_asr": SimpleNamespace(Session=FakeSession),
            "silero_vad_lite": SimpleNamespace(
                SileroVAD=lambda _rate: SimpleNamespace(process=lambda _frame: 1.0)
            ),
        }

    def run_fake(self, finish=True, gpu_available=True, port=0, sse_factory=None, broadcast_cls=None, device="auto"):
        request = {
            "type": "audio",
            "pcm": base64.b64encode(b"\x01\x00" * 32000).decode(),
        }
        lines = json.dumps(request) + "\n" + ('{"type":"finish"}\n' if finish else "")
        output = io.StringIO()
        modules = self._fake_inference_modules(gpu_available=gpu_available)
        if sse_factory is None:
            sse_factory = lambda *_args: SimpleNamespace(
                shutdown=lambda: None, server_close=lambda: None
            )
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "model.safetensors").write_bytes(b"weights")
            (root / "config.json").write_text("{}")
            with patch.dict(sys.modules, modules), patch.object(
                os, "nice"
            ), patch.object(
                sys, "stdin", SimpleNamespace(buffer=io.BytesIO(lines.encode()))
            ), patch.object(
                sys, "stdout", output
            ), patch.object(
                worker, "parent_watch", lambda _parent: None
            ), patch.object(
                worker, "sse_server", sse_factory
            ) if sse_factory is not False else patch.object(
                worker, "sse_server", wraps=worker.sse_server
            ), patch.object(
                worker,
                "Broadcast",
                broadcast_cls if broadcast_cls is not None else worker.Broadcast,
            ):
                worker.run(root, port, os.getpid(), device)
        return [json.loads(line) for line in output.getvalue().splitlines()]

    def test_feed_produces_draft_before_finish_and_final_is_refined(self):
        events = self.run_fake()
        self.assertEqual(
            [event["type"] for event in events], ["ready", "stream", "final"]
        )
        self.assertEqual(events[1]["draft"], "世")
        self.assertEqual(events[-1]["finalized"], "你好，世界。")
        self.assertEqual(events[-1]["draft"], "")
        self.assertIn(("device", "gpu"), FakeSession.calls)
        self.assertIn(("memory_limit", 4 * 1024**3), FakeSession.calls)
        self.assertIn(("cache_limit", 128 * 1024**2), FakeSession.calls)
        self.assertEqual(FakeSession.calls.count(("clear_cache",)), 3)
        self.assertLess(
            next(i for i, c in enumerate(FakeSession.calls) if c[0] == "cache_limit"),
            next(i for i, c in enumerate(FakeSession.calls) if c[0] == "load"),
        )
        init = next(call for call in FakeSession.calls if call[0] == "init")
        self.assertIsNone(init[1]["language"], "do not hard-code English")

    def test_unavailable_metal_and_forced_cpu_report_the_actual_device(self):
        for events in (self.run_fake(gpu_available=False), self.run_fake(device="cpu")):
            self.assertEqual(events[0]["device"], "cpu")
            self.assertEqual(events[-1]["finalized"], "你好，世界。")
        self.assertIn(("device", "cpu"), FakeSession.calls)
        self.assertNotIn(("device", "gpu"), FakeSession.calls)

    def test_only_gpu_startup_can_request_a_fresh_cpu_worker(self):
        with patch.object(FakeSession, "init_streaming", side_effect=RuntimeError("load failed")):
            with self.assertRaises(worker.GPUStartupError):
                self.run_fake()
            with self.assertRaisesRegex(RuntimeError, "load failed"):
                self.run_fake(device="cpu")

    def test_eof_does_not_promote_a_draft(self):
        events = self.run_fake(finish=False)
        self.assertEqual([event["type"] for event in events], ["ready", "stream"])
        self.assertNotIn(("finish",), FakeSession.calls)

    def test_missing_files_fail_before_any_server_or_model(self):
        with tempfile.TemporaryDirectory() as root, patch.object(
            worker, "sse_server"
        ) as server:
            with self.assertRaisesRegex(ValueError, "missing"):
                worker.run(Path(root), 0, os.getpid())
            server.assert_not_called()

    def test_subscribers_are_bounded_and_slow_clients_receive_latest_snapshot(self):
        events = worker.Broadcast()
        clients = [events.subscribe() for _ in range(16)]
        self.assertIsNone(events.subscribe())
        events.publish({"type": "stream", "finalized": "old", "draft": "wrong"})
        events.publish({"type": "stream", "finalized": "new", "draft": ""})
        self.assertEqual(clients[0].get_nowait()["finalized"], "new")

    def test_sse_is_loopback_only_and_rejects_cross_site_controls(self):
        events = worker.Broadcast()
        server = worker.sse_server(events, 0)
        url = f"http://127.0.0.1:{server.server_port}"
        try:
            for request in [
                urllib.request.Request(
                    url + "/stream", headers={"Origin": "https://evil.example"}
                ),
                urllib.request.Request(
                    url + "/stream", headers={"Host": "evil.example"}
                ),
                urllib.request.Request(url + "/stop"),
            ]:
                with self.assertRaises(urllib.error.HTTPError) as failure:
                    urllib.request.urlopen(request, timeout=2)
                self.assertIn(failure.exception.code, [403, 404])
            with urllib.request.urlopen(url + "/stream", timeout=2) as response:
                self.assertEqual(
                    response.headers["Content-Type"], "text/event-stream; charset=utf-8"
                )
                events.publish({"type": "stream", "finalized": "你好", "draft": "世界"})
                first = json.loads(response.readline().decode()[6:])
                self.assertEqual(first["draft"], "世界")
                response.readline()
                events.publish(
                    {"type": "final", "finalized": "你好，世界。", "draft": ""}
                )
                final = json.loads(response.readline().decode()[6:])
                self.assertEqual(final["type"], "stream")
                self.assertTrue(final["done"])
                self.assertEqual(final["draft"], "")
        finally:
            events.closed.set()
            server.shutdown()
            server.server_close()

    def test_port_conflict_preserves_stdout_transcription_and_occupant(self):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as occupant:
            occupant.bind(("127.0.0.1", 0))
            occupant.listen(1)
            port = occupant.getsockname()[1]

            events = self.run_fake(port=port, sse_factory=False)
            self.assertEqual(
                [event["type"] for event in events], ["ready", "stream", "final"]
            )
            self.assertEqual(
                events[0]["sse"],
                {"status": "unavailable", "reason": "port_in_use"},
            )
            self.assertEqual(events[1]["draft"], "世")
            self.assertEqual(events[-1]["finalized"], "你好，世界。")
            self.assertEqual(events[-1]["draft"], "")

            # Confirm the unrelated local listener still owns the port undisturbed.
            occupant.settimeout(2)
            with socket.create_connection(("127.0.0.1", port), timeout=2) as client:
                conn, _addr = occupant.accept()
                with conn:
                    conn.sendall(b"occupant-ok")
                self.assertEqual(client.recv(32), b"occupant-ok")

    def test_subprocess_stdout_succeeds_when_real_port_is_occupied(self):
        worker_path = str(Path(__file__).with_name("worker.py"))
        driver = """
import importlib.util, sys
from types import SimpleNamespace

class FakeAudio(list):
    @property
    def data(self):
        return bytearray(len(self) * 4)
    def astype(self, _dtype):
        return self
    def __truediv__(self, _value):
        return self
    def __getitem__(self, key):
        result = super().__getitem__(key)
        return FakeAudio(result) if isinstance(key, slice) else result

class FakeSession:
    def __init__(self, model):
        pass
    def init_streaming(self, **_kwargs):
        return SimpleNamespace(stable_text="", text="")
    def feed_audio(self, _audio, _state):
        return SimpleNamespace(stable_text="你好", text="你好世")
    def finish_streaming(self, _state):
        return SimpleNamespace(stable_text="你好，世界。", text="你好，世界。")

mlx_core = SimpleNamespace(
    metal=SimpleNamespace(is_available=lambda: True),
    cpu="cpu",
    device_info=lambda: {
        "memory_size": 16 * 1024**3,
        "max_recommended_working_set_size": 12 * 1024**3,
    },
    set_memory_limit=lambda _limit: None,
    set_cache_limit=lambda _limit: None,
    clear_cache=lambda: None,
    gpu="gpu",
    set_default_device=lambda _device: None,
)
sys.modules.update({
    "mlx": SimpleNamespace(__path__=[], core=mlx_core),
    "mlx.core": mlx_core,
    "numpy": SimpleNamespace(
        frombuffer=lambda raw, dtype: FakeAudio([0] * (len(raw) // 2)),
        float32=object(),
        ascontiguousarray=lambda audio: audio,
    ),
    "mlx_qwen3_asr": SimpleNamespace(Session=FakeSession),
    "silero_vad_lite": SimpleNamespace(
        SileroVAD=lambda _rate: SimpleNamespace(process=lambda _frame: 1.0)
    ),
})
spec = importlib.util.spec_from_file_location("openless_textstream_worker", sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
sys.argv = [sys.argv[1], *sys.argv[2:]]
raise SystemExit(module.main())
"""
        payload = (
            json.dumps(
                {
                    "type": "audio",
                    "pcm": base64.b64encode(b"\x01\x00" * 32000).decode(),
                }
            )
            + '\n{"type":"finish"}\n'
        )
        with tempfile.TemporaryDirectory() as root, socket.socket(
            socket.AF_INET, socket.SOCK_STREAM
        ) as occupant:
            model_dir = Path(root)
            (model_dir / "model.safetensors").write_bytes(b"weights")
            (model_dir / "config.json").write_text("{}")
            occupant.bind(("127.0.0.1", 0))
            occupant.listen(1)
            port = occupant.getsockname()[1]

            proc = subprocess.run(
                [
                    sys.executable,
                    "-I",
                    "-c",
                    driver,
                    worker_path,
                    "--model-dir",
                    str(model_dir),
                    "--parent",
                    str(os.getpid()),
                    "--port",
                    str(port),
                ],
                input=payload,
                text=True,
                capture_output=True,
                timeout=15,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertEqual(proc.stderr, "")
            events = [json.loads(line) for line in proc.stdout.splitlines()]
            self.assertEqual(
                [event["type"] for event in events], ["ready", "stream", "final"]
            )
            self.assertEqual(
                events[0]["sse"],
                {"status": "unavailable", "reason": "port_in_use"},
            )
            self.assertEqual(events[-1]["finalized"], "你好，世界。")
            self.assertNotIn(str(model_dir), proc.stdout)

            # Without --port, the worker runs stdout-only with no duplicate default port.
            proc_no_port = subprocess.run(
                [
                    sys.executable,
                    "-I",
                    "-c",
                    driver,
                    worker_path,
                    "--model-dir",
                    str(model_dir),
                    "--parent",
                    str(os.getpid()),
                ],
                input=payload,
                text=True,
                capture_output=True,
                timeout=15,
                check=False,
            )
            self.assertEqual(proc_no_port.returncode, 0, proc_no_port.stderr)
            self.assertEqual(proc_no_port.stderr, "")
            events_no_port = [
                json.loads(line) for line in proc_no_port.stdout.splitlines()
            ]
            self.assertEqual(events_no_port[0]["sse"], {"status": "disabled"})
            self.assertEqual(events_no_port[-1]["finalized"], "你好，世界。")

    def test_sse_failures_are_non_fatal_and_redact_error_details(self):
        secret = "/synthetic/secret/path token=fake-credential"

        def broken_sse(*_args):
            raise RuntimeError(secret)

        events = self.run_fake(sse_factory=broken_sse)
        self.assertEqual(
            events[0]["sse"], {"status": "unavailable", "reason": "init_failed"}
        )
        self.assertEqual(events[-1]["finalized"], "你好，世界。")
        self.assertNotIn(secret, json.dumps(events))

        def denied_sse(*_args):
            raise OSError(errno.EACCES, secret)

        events = self.run_fake(sse_factory=denied_sse)
        self.assertEqual(
            events[0]["sse"],
            {"status": "unavailable", "reason": "permission_denied"},
        )
        self.assertNotIn(secret, json.dumps(events))

        for bad_port in (-1, 70000, True):
            events = self.run_fake(port=bad_port, sse_factory=False)
            self.assertEqual(
                events[0]["sse"],
                {"status": "unavailable", "reason": "invalid_port"},
            )
            self.assertEqual(events[-1]["finalized"], "你好，世界。")

        class BrokenBroadcast(worker.Broadcast):
            def publish(self, _event):
                raise RuntimeError(secret)

        class BrokenShutdownServer:
            def shutdown(self):
                raise RuntimeError(secret)

            def server_close(self):
                raise RuntimeError(secret)

        events = self.run_fake(
            sse_factory=lambda *_args: BrokenShutdownServer(),
            broadcast_cls=BrokenBroadcast,
        )
        self.assertEqual(events[0]["sse"], {"status": "listening"})
        self.assertEqual(events[1]["draft"], "世")
        self.assertEqual(events[-1]["finalized"], "你好，世界。")
        self.assertEqual(
            events[-1]["sse"],
            {"status": "unavailable", "reason": "publish_failed"},
        )
        self.assertNotIn(secret, json.dumps(events))

        # Live free loopback port reports listening and cleans up cleanly.
        events = self.run_fake(port=0, sse_factory=False)
        self.assertEqual(events[0]["sse"], {"status": "listening"})
        self.assertEqual(events[-1]["finalized"], "你好，世界。")


if __name__ == "__main__":
    unittest.main()
