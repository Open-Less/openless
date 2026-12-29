"""Inspect the visible OpenLess frame on each Linux fixture's private bus."""
import re
import subprocess
import sys
import time
from pathlib import Path

import gi
import pyatspi

gi.require_version("Atspi", "2.0")
from gi.repository import GLib

pid = int(sys.argv[1])
mode = sys.argv[2]
deadline = time.monotonic() + 9
expected = None
if mode.isdecimal():
    expected = Path(f"answer{mode}").read_text().splitlines()[0]


def live_children(parent):
    # AT-SPI gets the count and each child separately. A replacement between
    # those calls may return NULL instead of raising an out-of-range error.
    # Discard this read rather than interpreting a partial tree as an absence.
    if parent is None:
        raise IndexError("AT-SPI desktop is not available")
    for child in parent:
        if child is None:
            raise IndexError("AT-SPI child was replaced while enumerating")
        yield child


def visible_items():
    # Neither the GTK receiver nor the test server is evidence that the
    # history view refreshed. AccessKit publishes only on-screen text.
    for app in live_children(pyatspi.Registry.getDesktop(0)):
        if app.get_process_id() != pid:
            continue
        for frame in live_children(app):
            if frame.name != "OpenLess":
                continue
            for item in live_children(frame):
                name = item.name
                if name:
                    yield name, item
                try:
                    text = item.queryText().getText(0, -1)
                    if text and text != name:
                        yield text, item
                except NotImplementedError:
                    continue


def has_record(items, summary):
    # Each history row is a single pressable AccessKit node. Its label joins
    # the timestamp, duration, complete first line, style and status with spaces.
    for label, item in items.items():
        if f" {summary} " not in f" {label} ":
            continue
        try:
            if item.queryAction().nActions:
                return True
        except NotImplementedError:
            continue
    return False


def wait_for(label, accepts, timeout=6):
    limit = time.monotonic() + timeout
    while time.monotonic() < limit:
        try:
            for name, item in visible_items():
                if accepts(name):
                    return item
        except (GLib.Error, RuntimeError, IndexError):
            pass
        time.sleep(0.05)
    raise AssertionError(f"Missing visible OpenLess control or feedback: {label}")


def check_recovery():
    bell = wait_for("unread inbox", lambda name: re.fullmatch(r"Notifications \([1-9][0-9]*\)", name))
    print("PASS positive unread count on actual inbox button:", bell.name)
    assert bell.queryAction().doAction(0)
    for label, value in [
        ("Copy result", "輸入 foo_bar/src.ts"),
        ("Copy original", Path("answer8").read_text()),
        ("Copy result", "輸入 foo_bar/src.ts"),
    ]:
        button = wait_for(label, lambda name: name == label)
        assert button.queryAction().doAction(0)
        feedback = f"{label} · Copied"
        wait_for(feedback, lambda name: name == feedback)
        pasted = subprocess.check_output(["xclip", "-o", "-selection", "clipboard"], timeout=3)
        assert pasted == value.encode(), f"Incorrect clipboard after {label}"
        print(f"PASS actual inbox action: {label}, visible confirmation and exact X11 clipboard")


if mode == "guide":
    action = wait_for("Explore first", lambda name: name == "Explore first", timeout=10)
    print("AT-SPI", action.getRoleName(), action.name)
    subprocess.run(["import", "-window", sys.argv[3], "-resize", "1200x900>", sys.argv[4]], check=True)
    assert action.queryAction().doAction(0)
    sys.exit(0)

if mode == "recovery":
    check_recovery()
    sys.exit(0)

if mode == "usage":
    rate = wait_for("weighted cache rate", lambda name: name == "45.0%")
    assert rate.description == "45% · 900 / 2000", rate.description
    wait_for("three comparable calls out of four", lambda name: name == "已覆盖 3/4 次")
    print("PASS visible weighted cache hit rate: 900/2000 = 45.0%, three comparable calls out of four")
    sys.exit(0)


skipped = False
nodes = {}
while time.monotonic() < deadline:
    try:
        nodes = dict(visible_items())
        if mode != "ready" and "Locally stored transcripts." in nodes:
            if mode == "empty" and "No dictations yet" in nodes:
                break
            if expected and has_record(nodes, expected) and "No dictations yet" not in nodes:
                break
    except (GLib.Error, RuntimeError, IndexError):
        # An AccessKit update can replace a node while AT-SPI reads it.
        time.sleep(0.1)
        continue
    # Actions have side effects. Never replay one on a failed D-Bus response.
    if mode == "ready":
        if "Explore first" in nodes and not skipped:
            assert nodes["Explore first"].queryAction().doAction(0)
            skipped = True
        elif "History" in nodes and "Explore first" not in nodes:
            break
    time.sleep(0.1)
else:
    from collections import Counter
    print("Visible OpenLess roles:", Counter(item.getRoleName() for item in nodes.values()))
    if expected:
        print("First-line match lengths:", [len(label) for label in nodes if expected in label])
    raise AssertionError(
        f"History UI did not reach {mode}: {len(nodes)} labels, "
        f"history={'Locally stored transcripts.' in nodes}, "
        f"empty={'No dictations yet' in nodes}, expected_in_action={bool(expected and has_record(nodes, expected))}"
    )
print(f"PASS OpenLess history UI: {mode}")
