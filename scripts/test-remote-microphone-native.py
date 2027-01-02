#!/usr/bin/env python3
"""Real TLS desktop adapter + production Core + JNI/C ABI native senders.
Microphone PCM and desktop ASR/editor are explicit fixtures, not device acceptance.
Run after building both host cdylibs and compiling the Kotlin main. See docs.
"""
import ctypes
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory(prefix="openless-native-mic-") as temp:
    pairing = Path(temp) / "pairing.json"
    env = dict(os.environ, OPENLESS_NATIVE_FIXTURE=str(pairing))
    process = subprocess.Popen([
        "cargo", "test", "--manifest-path", str(root / "openless-all/app/crates/openless-core/Cargo.toml"),
        "--locked", "--test", "remote_input_contract", "native_microphone_bridge_fixture", "--", "--ignored", "--nocapture"
    ], env=env)
    try:
        deadline = time.monotonic() + 120
        while not pairing.exists():
            if process.poll() is not None:
                raise RuntimeError("desktop fixture exited before ready")
            if time.monotonic() > deadline:
                raise TimeoutError("desktop fixture not ready")
            time.sleep(0.05)
        subprocess.run([
            "java", "--enable-native-access=ALL-UNNAMED", "-cp", os.environ["REMOTE_MIC_JNI_CLASSPATH"],
            "com.openless.app.OpenLessNativeKt", str(pairing)
        ], check=True, timeout=40)
        lib = ctypes.CDLL(os.environ["IME_HARMONY_LIVE_LIBRARY"])
        lib.openless_invoke.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
        lib.openless_invoke.restype = ctypes.c_void_p
        lib.openless_free.argtypes = [ctypes.c_void_p]
        lib.openless_free.restype = None
        def invoke(args):
            pointer = lib.openless_invoke(b"remote_microphone", json.dumps(args).encode())
            try:
                return json.loads(ctypes.string_at(pointer))
            finally:
                lib.openless_free(pointer)
        def call(args):
            reply = invoke(args)
            assert reply["ok"], reply
            return reply["value"]
        assert call({"action": "status"})["state"] == "WAIT_PEER"
        pair = json.loads(pairing.read_text())
        for qr in (False, True):
            request = dict(pair, action="pair")
            if not qr:
                del request["cert_sha256"]
            bound = call(request)
            assert bound["state"] == "BOUND"
            epoch = bound["epoch"]
            def action(name, **values):
                return dict(action=name, epoch=epoch, **values)
            call(action("connect"))
            call(action("heartbeat"))
            first = call(action("start"))
            assert call(action("pcm", pcm="AQACAA=="))["sequence"] == 0
            assert call(action("pcm", pcm="AwAEAA=="))["sequence"] == 1
            if not qr:
                call(action("stop"))
            else:
                old_epoch = epoch
                epoch = call(action("disconnect"))["epoch"]
                assert epoch != old_epoch
                call(action("connect"))
                assert not call({"action": "status"})["recording"]
                assert not invoke(dict(action="pcm", epoch=old_epoch, pcm="AQACAA=="))["ok"]
                second = call(action("start"))
                assert second["session_id"] != first["session_id"]
            call(action("unbind"))
            assert not invoke(action("pcm", pcm="AQACAA=="))["ok"]
            assert call({"action": "status"})["state"] == "UNBOUND"
            print("real C ABI:", "QR pin + live reconnect cancels (new UUID) + active unbind" if qr else "manual PAKE + explicit stop", "passed", flush=True)
        pairing.with_suffix(".done").touch()
        assert process.wait(timeout=15) == 0
        print(pairing.with_suffix(".stats").read_text())
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
