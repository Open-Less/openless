"""Exercise the installed Linux CLI with the pinned runtime and bundled speech sample."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time


def call(binary, command, **arguments):
    reply = subprocess.run(
        [binary, "ctl", "config", "call", command],
        input=json.dumps(arguments), capture_output=True, text=True, timeout=135,
    )
    if reply.returncode:
        raise RuntimeError(f"{command} failed: {reply.stderr[-320:]}")
    return json.loads(reply.stdout)


def main():
    binary, output = sys.argv[1:]
    if os.getenv("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Run in the desktop verification job")
    alias = "sense-voice-small-zh"
    report = {"model": alias, "passed": False}
    try:
        status = call(binary, "sherpa_engine_prepare")
        if status.get("phase") != "ready":
            raise RuntimeError(f"Engine preparation returned {status.get('phase')}")
        call(binary, "sherpa_onnx_asr_download_model", modelAlias=alias)
        deadline = time.monotonic() + 360
        while time.monotonic() < deadline:
            catalog = call(binary, "sherpa_onnx_asr_catalog")
            if any(model["alias"] == alias and model["cached"] for model in catalog):
                break
            time.sleep(3)
        else:
            raise TimeoutError("Model download did not complete")
        result = call(binary, "sherpa_onnx_asr_test_model", modelAlias=alias)
        report.update(result)
        if result.get("backend") != "sherpa-onnx" or result.get("audioMs", 0) <= 0:
            raise RuntimeError("Missing native transcription evidence")
        if not re.search(r"\bthis is a test\b", result["transcribedText"], re.IGNORECASE):
            raise RuntimeError("Unexpected speech recognition result")
        report["passed"] = True
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        Path(output).write_text(json.dumps(report, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
