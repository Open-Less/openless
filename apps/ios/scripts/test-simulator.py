#!/usr/bin/env python3
"""Run a focused OpenLess app and UI smoke test on a disposable iPhone."""
import json
import os
import signal
import subprocess
import sys
import tempfile
from pathlib import Path
from uuid import UUID, uuid4

IOS = Path(__file__).resolve().parents[1]
REPO = IOS.parents[1]
SIMCTL = ["xcrun", "simctl"]
# Select cases that need no installed keyboard, speech model or microphone permission.
CASES = [
    "OpenLessAppTests/EndToEndVoiceAndSenseVoiceTests/testCoreBridgeRetriesInitializationAfterStorageBecomesAvailable",
    "OpenLessAppTests/EndToEndVoiceAndSenseVoiceTests/testLiveCoreHostVocabularyGroupsCreateSwitchAndKeyboardSnapshot",
    "OpenLessAppTests/EndToEndVoiceAndSenseVoiceTests/testLiveCoreHostCorrectionSyncAndColdVoiceRecordIngestion",
    "OpenLessAppTests/EndToEndVoiceAndSenseVoiceTests/testCancellingDuringHostProbePreventsCaptureAndHandoff",
    "OpenLessAppTests/IOSPermissionLayerTests/testOnDemandAudioControllerNeverPretendsAuthorizedWhenUndeterminedOrDenied",
    "OpenLessUITests/OpenLessUITests/testAccountSettingsDockVisibilityAfterFastSwipeBack",
]


def latest_runtime():
    runtimes = json.loads(subprocess.check_output([*SIMCTL, "list", "runtimes", "--json"]))["runtimes"]
    available = {
        tuple(map(int, runtime["version"].split("."))): runtime["identifier"]
        for runtime in runtimes
        if runtime["isAvailable"] and runtime["identifier"].startswith("com.apple.CoreSimulator.SimRuntime.iOS-")
    }
    if not available or max(available) < (17,):
        sys.exit("OpenLess tests require an installed iOS 17 or newer Simulator runtime.")
    return available[max(available)]


def verify_results(bundle):
    report = json.loads(subprocess.check_output([
        "xcrun", "xcresulttool", "get", "test-results", "tests", "--path", bundle,
    ]))
    pending = list(report["testNodes"])
    passed = []
    while pending:
        node = pending.pop()
        pending.extend(node.get("children", []))
        if node["nodeType"] == "Test Case":
            case = node["nodeIdentifier"].removesuffix("()")
            if node["result"] != "Passed":
                sys.exit(f"{case} {node['result']}")
            passed.append(case)
    expected = [case.split("/", 1)[1] for case in CASES]
    if not passed or sorted(passed) != sorted(expected):
        sys.exit(f"Expected {expected}, got {passed}")


def smoke():
    runtime = latest_runtime()
    with tempfile.TemporaryDirectory(prefix="openless-smoke-") as scratch:
        # Reuse native dependency setup, project generation and product validation.
        subprocess.run([
            "node", "scripts/cicd/cli.mjs", "ios", "--target", "simulator", "--mode", "debug",
            "--no-ipa", "--no-cache-cleanup", "--output-dir", Path(scratch) / "out",
        ], cwd=REPO, env={**os.environ, "OPENLESS_DERIVED_DATA": scratch}, check=True)
        bundle = IOS / "Artifacts" / f"smoke-{uuid4()}.xcresult"
        bundle.parent.mkdir(exist_ok=True)
        device = subprocess.check_output([
            *SIMCTL, "create", f"OpenLess QA {uuid4()}", "iPhone 15 Pro", runtime,
        ], text=True).strip()
        # Never feed a simctl alias such as 'booted' or 'unavailable' to teardown.
        try:
            UUID(device)
        except ValueError:
            sys.exit(f"simctl create returned an invalid device ID: {device!r}")
        try:
            print(f"OpenLess QA {device} on {runtime}, results in {bundle}", flush=True)
            subprocess.run([*SIMCTL, "bootstatus", device, "-b"], check=True, timeout=300)
            subprocess.run([
                "xcodebuild", "-project", IOS / "OpenLess.xcodeproj", "-scheme", "OpenLess",
                "-configuration", "Debug", "-derivedDataPath", scratch,
                "-destination", f"platform=iOS Simulator,id={device}", "-resultBundlePath", bundle,
                "-parallel-testing-enabled", "NO", "-testLanguage", "en", "-testRegion", "US",
                *(f"-only-testing:{case}" for case in CASES),
                "CODE_SIGN_IDENTITY=-", "DEVELOPMENT_TEAM=", "test",
            ], cwd=IOS, check=True)
            verify_results(bundle)
        finally:
            try:
                subprocess.run([*SIMCTL, "shutdown", device], check=True, timeout=60)
            finally:
                subprocess.run([*SIMCTL, "delete", device], check=True, timeout=60)
    print(f"All {len(CASES)} OpenLess simulator smoke tests passed.")


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda signum, frame: sys.exit(128 + signum))
    smoke()
