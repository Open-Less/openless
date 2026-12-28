"""Check painted surfaces on the isolated X11 smoke display, after window mapping."""
import os
from pathlib import Path
import subprocess
import sys
import time

if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    raise RuntimeError("screen capture requires a disposable hosted runner")

window = sys.argv[1]
assert window.isdecimal()
root = Path(os.environ["RUNNER_TEMP"])
main = root / "native-initial.png"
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
    capture("root", capsule)
    content = colors(main, "-gravity", "Center", "-crop", "760x540+0+0", "+repage")
    # This strip sits below the main window and covers the bottom-center
    # recording control, excluding the window manager's frame and title bar.
    control = colors(capsule, "-gravity", "South", "-crop", "220x42+0+0", "+repage")
    elapsed = time.monotonic() - started
    if content >= 32 and control >= 32:
        break
    if elapsed >= 8:
        raise AssertionError(f"Unpainted desktop or capsule: main={content}, control={control}")
    time.sleep(0.1)
active = subprocess.check_output(["xdotool", "getactivewindow"], timeout=3, text=True).strip()
assert active == window, "Capsule changed the foreground while painting"
print(f"PASS painted desktop and capsule: main={content}, control={control} colors, "
      f"{attempts} capture(s) in {elapsed:.3f}s including screenshot and decoding time")
