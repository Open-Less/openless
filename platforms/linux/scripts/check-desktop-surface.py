"""Inspect the visible OpenLess frame on each Linux fixture's private bus."""
import json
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


def wait_for(label, accepts, timeout=6, *, role=None):
    limit = time.monotonic() + timeout
    while time.monotonic() < limit:
        try:
            for name, item in visible_items():
                if accepts(name) and (role is None or item.getRole() == role):
                    return item
        except (GLib.Error, RuntimeError, IndexError):
            pass
        time.sleep(0.05)
    raise AssertionError(f"Missing visible OpenLess control or feedback: {label}")


def check_recovery():
    bell = wait_for("unread inbox", lambda name: re.fullmatch(r"Notifications \([1-9][0-9]*\)", name))
    # An unread-count change must not invalidate an AT-SPI action already in flight.
    assert bell.path == Path("inbox-node").read_text(), "Notification count replaced the inbox control"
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


def check_usage():
    rate = wait_for("weighted cache rate", lambda name: name == "45.0%")
    assert rate.description == "45% · 900 / 2000", rate.description
    wait_for("three comparable calls out of four", lambda name: name == "已覆盖 3/4 次")
    print("PASS visible weighted cache hit rate: 900/2000 = 45.0%, three comparable calls out of four")


def capture_pages():
    window, directory = sys.argv[3:]
    chinese = mode == "zh-pages"
    assets = Path(__file__).resolve().parents[3] / "crates/desktop-ui/assets"
    messages = json.loads((assets / "desktop.json").read_text())
    messages["usage.asr"] = json.loads((assets / "usage.json").read_text())["asr"]

    def same_frame(left, right):
        # Ignore subpixel changes and a blinking caret on the small grayscale preview.
        return left is not None and sum(abs(a - b) > 3 for a, b in zip(left, right)) <= 4

    last_page = None

    def capture(page, key, *, changed=True):
        nonlocal last_page
        label = messages[key][1 if chinese else 0]
        # Search results and sidebar buttons repeat each settings section's title.
        if key.startswith("modal.sections."):
            wait_for(page, lambda name: label == name, role=pyatspi.ROLE_HEADING)
        else:
            wait_for(page, lambda name: label in name)
        path = Path(directory) / f"native-{'zh-' if chinese else ''}{page}.png"
        # AccessKit may publish the new tree while X11 still shows the previous page.
        limit = time.monotonic() + 8
        previous = None
        while time.monotonic() < limit:
            subprocess.run(["import", "-window", window, "-resize", "1200x900>", str(path)],
                           check=True, timeout=5)
            current = subprocess.check_output(
                ["convert", str(path), "-resize", "64x48!", "-depth", "8", "gray:-"], timeout=5)
            assert len(current) == 64 * 48 and min(current) != max(current), path
            if same_frame(previous, current) and (not changed or not same_frame(last_page, current)):
                last_page = current
                print("PASS page", path.name, key, flush=True)
                return
            previous = current
            time.sleep(0.1)
        raise AssertionError(f"No settled frame for {page} after {key} appeared")

    def send(*args):
        subprocess.run(["xdotool", *args], check=True, timeout=5)

    if mode == "guide":
        action = wait_for("Explore first", lambda name: name == "Explore first", timeout=10)
        capture("guide", "desktopGuide.skipAll")
        assert action.queryAction().doAction(0)
        capture("overview", "overview.title")
        return

    for page, shortcut, key in [
        ("overview", "ctrl+1", "overview.title"),
        ("history", "ctrl+2", "history.desc"),
        ("dictionary", "ctrl+3", "vocab.desc"),
        ("dialog", "ctrl+n", "vocab.newWordTitle"),
        ("styles", "ctrl+4", "style.pack.desc"),
        ("marketplace", "ctrl+5", "marketplace.desc"),
        ("automatic-styles", "ctrl+6", "appStyles.priority"),
        ("corrections", "ctrl+7", "vocab.corrections.tip"),
        ("translation", "ctrl+8", "translation.desc"),
        ("quick-notes", "ctrl+9", "quickNote.desc"),
        ("usage", "ctrl+u", "usage.asr"),
        ("settings", "ctrl+comma", "modal.sections.general"),
    ]:
        if (page == "overview" and not chinese) or (page == "dialog" and chinese):
            continue
        if page == "styles" and not chinese:
            send("key", "Escape")
        send("key", "--delay", "90", shortcut)
        if chinese and page == "usage":
            check_usage()
        capture(page, key)
        if chinese and page == "usage":
            send("mousemove", "--window", window, "740", "510", "click", "--repeat", "5", "--delay", "55", "5")
            capture("usage-cache", "usage.asr", changed=False)

    if not chinese:
        for page, query, key in [
            ("shortcuts", "shortcuts", "modal.sections.shortcuts"),
            ("models", "models", "modal.sections.services"),
            ("cloud", "cloud services", "modal.sections.cloudServices"),
        ]:
            send("key", "--delay", "80", "ctrl+k")
            send("type", "--delay", "25", query)
            send("key", "Return")
            capture(page, key)


if mode in ("guide", "pages", "zh-pages"):
    capture_pages()
    sys.exit(0)

if mode == "recovery":
    check_recovery()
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
if mode == "empty":
    mailbox = wait_for("inbox", lambda name: re.fullmatch(r"Notifications(?: \([0-9]+\))?", name))
    assert mailbox.queryAction().nActions
    Path("inbox-node").write_text(mailbox.path)
print(f"PASS OpenLess history UI: {mode}")
