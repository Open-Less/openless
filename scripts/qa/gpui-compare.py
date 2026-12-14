"""Alternate the two release executables on a single desktop and retain every sample."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import time
from types import SimpleNamespace

qa = runpy.run_path(str(Path(__file__).with_name("gpui-desktop.py")))


def measure(binary, folder):
    folder.mkdir(parents=True, exist_ok=False)
    args = SimpleNamespace(out=folder, bin=binary, suite="full", journeys=False, legacy_egui=False)
    with binary.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    report = dict(binary_sha256=digest, window_ms=[], samples=[], bounds=[], interactions=[], verified=[])
    return qa["Run"](args, report)


def trial(run, index):
    run.index = index
    run.tree = qa["Tree"](run.args.bin, run.args.out)
    try:
        run.launch()
        # Keep the first post-launch second in the trace. Late worker startup and
        # shader compilation can still be active after the window becomes visible.
        time.sleep(5)
        run.sample("settling")
        time.sleep(5)
        run.sample("settled")
        for offset in range(3):
            run.interact((index - 1) * 3 + offset + 1, check_appearance=False)
        run.check_window()
        run.sample("finished")
        time.sleep(2)
        run.sample("post_input_settling")
        time.sleep(5)
        run.sample("post_input_idle")
    except Exception as error:
        run.report["error"] = str(error)
        run.tree.save_stderr(run.args.out)
        raise
    finally:
        run.tree.stop()


def collect(report):
    series = {"window_ms": report["window_ms"]}
    for action in ("settings", "home"):
        series[action + "_ms"] = [
            event["first_change_ms"] for event in report["interactions"] if event["action"] == action
        ]
    for sample in report["samples"]:
        if sample["phase"] in ("idle", "settling", "settled", "finished", "post_input_settling", "post_input_idle"):
            for field in ("rss_bytes", "cpu_pct_one_core"):
                if field == "cpu_pct_one_core" and sample["interval_s"] < 0.05:
                    continue
                series.setdefault(sample["phase"] + "_" + field, []).append(sample[field])
    return {name: qa["summary"](values) for name, values in series.items() if values}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("This comparison uses a disposable hosted account.")
    sessions = {
        "baseline": measure(args.baseline.resolve(strict=True), args.out / "baseline"),
        "candidate": measure(args.candidate.resolve(strict=True), args.out / "candidate"),
    }
    result = {"complete": False, "order": [], "metrics": {}}
    try:
        for index in range(1, 11):
            for name in (list(sessions) if index % 2 else list(reversed(sessions))):
                result["order"].append(name)
                trial(sessions[name], index)
        result["complete"] = True
    finally:
        for name, run in sessions.items():
            result["metrics"][name] = collect(run.report)
            (run.args.out / "report.json").write_text(json.dumps(run.report, indent=2), encoding="utf8")
        (args.out / "comparison.json").write_text(json.dumps(result, indent=2), encoding="utf8")
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
