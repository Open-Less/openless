"""Check painted surfaces on the isolated X11 smoke display, after window mapping."""
import argparse
import os
from pathlib import Path
import subprocess
import time

if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    raise RuntimeError("screen capture requires a disposable hosted runner")

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("window")
parser.add_argument("--window-only", choices=("dictionary", "reopened"))
args = parser.parse_args()
window = args.window
assert window.isdecimal()
root = Path(os.environ["RUNNER_TEMP"])
main = root / {None: "native-initial.png", "dictionary": "native-dictionary-initial.png",
               "reopened": "native-reopened.png"}[args.window_only]
capsule = root / "native-capsule.png"


def capture(target, path):
    subprocess.run(["import", "-window", target, "-resize", "1200x900>", str(path)],
                   check=True, timeout=5)


def colors(path, *selection):
    result = subprocess.check_output(
        ["convert", str(path), *selection, "-format", "%k", "info:"], timeout=5)
    return int(result)


# X11 publishes the main window and the overlay geometry before the compositor
# has to show any pixels. In particular, the title bar alone is already colorful.
started = time.monotonic()
attempts = 0
while True:
    attempts += 1
    capture(window, main)
    content = colors(main, "-gravity", "Center", "-crop", "760x540+0+0", "+repage")
    control = None
    if not args.window_only:
        # Only the desktop preview launches the bottom-center recording control.
        capture("root", capsule)
        control = colors(capsule, "-gravity", "South", "-crop", "220x42+0+0", "+repage")
    elapsed = time.monotonic() - started
    if content >= 32 and (args.window_only or control >= 32):
        break
    if elapsed >= 8:
        raise AssertionError(f"Unpainted surface: main={content}, control={control}")
    time.sleep(0.1)
active = subprocess.check_output(["xdotool", "getactivewindow"], timeout=3, text=True).strip()
assert active == window, "Main window lost focus while painting"
surface = args.window_only or "desktop and capsule"
print(f"PASS painted {surface}: main={content}, control={control} colors, "
      f"{attempts} capture(s) in {elapsed:.3f}s including screenshot and decoding time")
