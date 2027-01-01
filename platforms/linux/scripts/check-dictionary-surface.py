"""Exercise the installed desktop on the smoke action's disposable X11 display."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

import pyatspi
from gi.repository import GLib

if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or not sys.platform.startswith("linux"):
    raise RuntimeError("Dictionary acceptance requires a GitHub-hosted Linux runner")
profile = Path(os.environ["OPENLESS_DATA_DIR"])
if profile != Path.home() / "profile" or profile.is_symlink():
    raise RuntimeError("Expected the isolated Dictionary fixture profile")

WORDS = [f"orbit{i:02}" for i in range(60)]
if sys.argv[1:] == ["seed"]:
    profile.mkdir(mode=0o700)
    # Use the normal first-launch dictionary importer, in persisted grid order.
    with (profile / "dictionary.json").open("x") as file:
        json.dump([dict(id=word, phrase=word, enabled=True, hits=0, note=None,
                        createdAt="2026-01-01T00:00:00Z")
                   for word in ["orbis", *WORDS]], file)
    sys.exit(0)

pid, window, evidence = sys.argv[1:]
BAR = ("60 words selected", "Select All Results", "Delete selected (60)", "Done")


def run(*args):
    return subprocess.check_output(args, text=True, timeout=5).strip()


def capture(state):
    run("import", "-window", window, str(Path(evidence) / f"native-dictionary-{state}.png"))


def bounds(item):
    rect = item.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    assert rect.width > 0 and rect.height > 0
    return rect.x, rect.y, rect.width, rect.height


def snapshot():
    nodes = {}
    labels = []
    for app in pyatspi.Registry.getDesktop(0):
        if app is None:
            raise IndexError
        if app.get_process_id() != int(pid):
            continue
        for frame in app:
            if frame is None:
                raise IndexError
            if frame.name != "OpenLess":
                continue
            for item in frame:
                if item is None:
                    raise IndexError
                name = item.name or ""
                desc = item.description or ""
                if not name:
                    try:
                        name = item.queryText().getText(0, -1) or ""
                    except NotImplementedError:
                        pass
                if len(labels) < 65:
                    labels.append((item.getRoleName(), name[:55], desc[:35]))
                if name in WORDS or name == "orbis":
                    # The switch and the card share a phrase. Measure the full
                    # card in both modes, never its label or enable switch.
                    if item.getRole() not in (pyatspi.ROLE_PUSH_BUTTON, pyatspi.ROLE_CHECK_BOX):
                        continue
                elif re.fullmatch(r"Notifications(?: \([1-9][0-9]*\))?", name):
                    name = "bell"
                elif name == "Dictionary":
                    # The disclosure in the page header is to the right of
                    # the navigation item. Ignore the noninteractive heading.
                    try:
                        if not item.queryAction().nActions:
                            continue
                    except NotImplementedError:
                        continue
                    if name in nodes and bounds(nodes[name])[0] > bounds(item)[0]:
                        continue
                elif name not in (*BAR, "Search", "OpenLess", "Select", "0 words selected",
                                   "Delete selected (0)", "History", "Explore first"):
                    continue
                nodes[name] = item
    return nodes, labels


def settled(*required, absent=(), allow_guide=False):
    limit = time.monotonic() + 7
    previous = None
    seen = []
    while time.monotonic() < limit:
        try:
            nodes, seen = snapshot()
            if allow_guide and "Explore first" in nodes:
                return nodes, {}
            if all(key in nodes for key in required) and not set(absent).intersection(nodes):
                geometry = {key: bounds(nodes[key]) for key in required}
                if previous == geometry:
                    return nodes, geometry
                previous = geometry
            else:
                previous = None
        except (GLib.Error, RuntimeError, IndexError):
            previous = None
        time.sleep(0.25)
    capture("unexpected")
    raise AssertionError(f"Expected {required} without {absent}, saw {seen}")


def press(item):
    # Retry reads only. Never repeat an action on a lost reply.
    assert item.queryAction().doAction(0)


def wheel(number):
    # Wheel only, anchored inside the first measured grid cell.
    run("xdotool", "mousemove", "--window", window, str(rx + rw // 2), str(ry + rh // 2),
        "click", "--repeat", "48", "--delay", "45", number)


# Keep one AT-SPI client alive across onboarding and navigation. Exiting the
# only observer deactivates AccessKit during the transition to the workspace.
guide, _ = settled("History", "OpenLess", "bell", allow_guide=True)
if "Explore first" in guide:
    press(guide["Explore first"])
settled("History", "OpenLess", "bell", absent=("Explore first",))
run("xdotool", "windowactivate", "--sync", window)
assert run("xdotool", "getactivewindow") == window
run("xdotool", "key", "--delay", "80", "ctrl+3")
settled("Search", "orbis", WORDS[0])
run("xdotool", "key", "--delay", "80", "ctrl+f")
run("xdotool", "type", "--delay", "50", "orbit")
nodes, idle = settled("Search", WORDS[0], "Dictionary", "OpenLess", "bell",
                      absent=(*BAR, "orbis", WORDS[-1]))
assert nodes[WORDS[0]].getRole() == pyatspi.ROLE_PUSH_BUTTON
assert nodes[WORDS[0]].queryAction().nActions > 0
capture("unselected")
bx, by, bw, bh = idle["OpenLess"]
x, y, w, h = idle["bell"]
assert bx + bw <= x and abs(by + bh / 2 - y - h / 2) <= 3, idle
press(nodes["Dictionary"])
menu, _ = settled("Select")
press(menu["Select"])
empty, initial = settled("0 words selected", "Select All Results", "Delete selected (0)", "Done",
                         "Search", WORDS[0], absent=("Select",))
assert empty[WORDS[0]].getRole() == pyatspi.ROLE_CHECK_BOX
assert not empty[WORDS[0]].getState().contains(pyatspi.STATE_CHECKED)
assert all(initial[key] == idle[key] for key in ("Search", WORDS[0])), (idle, initial)
press(empty["Select All Results"])
selected, top = settled(*BAR, "Search", WORDS[0], absent=("orbis", WORDS[-1]))
assert selected[WORDS[0]].getState().contains(pyatspi.STATE_CHECKED)
capture("selection")
size = dict(line.split("=") for line in run("xdotool", "getwindowgeometry", "--shell", window).splitlines())
width, height = int(size["WIDTH"]), int(size["HEIGHT"])
assert top["Search"] == idle["Search"] and top[WORDS[0]] == idle[WORDS[0]], (idle, top)
rx, ry, rw, rh = top[WORDS[0]]
assert top["Search"][1] + top["Search"][3] <= ry
for key in BAR:
    x, y, w, h = top[key]
    assert 0 <= x < x + w <= width and ry + rh < y and height * .8 < y < y + h <= height, top
for key in BAR[1:]:
    assert selected[key].queryAction().nActions > 0, key

wheel("5")
scrolled, bottom = settled(*BAR, "Search", WORDS[-1], absent=(WORDS[0],))
assert scrolled[WORDS[-1]].getState().contains(pyatspi.STATE_CHECKED)
capture("scrolled")
assert all(bottom[key] == top[key] for key in (*BAR, "Search")), (top, bottom)
_, last_y, _, last_h = bottom[WORDS[-1]]
assert abs(last_h - rh) <= 1 and ry <= last_y and last_y + last_h < min(bottom[k][1] for k in BAR), bottom
press(scrolled["Done"])
_, done = settled("Search", WORDS[-1], absent=(*BAR, "orbis", WORDS[0]))
assert done["Search"] == idle["Search"], done
capture("done")
# A cleared or shortened query would put "orbis" back in the first cell.
wheel("4")
_, restored = settled("Search", WORDS[0], absent=(*BAR, "orbis", WORDS[-1]))
assert all(restored[key] == idle[key] for key in ("Search", WORDS[0])), (idle, restored)
print("PASS Dictionary and bell bounds", idle, top, bottom, done)
