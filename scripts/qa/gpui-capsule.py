"""Exercise the packaged Linux app and a separate focused text editor in a disposable desktop."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def run(*args, **kwargs):
    return subprocess.check_output(args, text=True, timeout=40, **kwargs).strip()


def wait_for(condition, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            if condition():
                return
        except subprocess.CalledProcessError:
            pass
        time.sleep(0.15)
    raise RuntimeError(f'{condition.__name__} did not become ready')


def keyboard_target():
    if not wayland:
        return run('xdotool', 'getwindowfocus')
    tree = json.loads(run('swaymsg', '-t', 'get_tree', '-r'))
    pending = [tree]
    while pending:
        node = pending.pop()
        if node.get('focused'):
            return (node['id'], node.get('name'))
        pending.extend(node.get('nodes', []) + node.get('floating_nodes', []))
    return None


def screenshot(stage):
    path = output / f'{stage}.png'
    if wayland:
        run('grim', str(path))
    else:
        run('scrot', str(path))
    return path


def check_focus():
    for _ in range(8):
        if keyboard_target() != target:
            raise RuntimeError('Foreground keyboard target changed')
        time.sleep(0.08)


def config(command, **arguments):
    return json.loads(run(binary, 'ctl', 'config', 'call', command, input=json.dumps(arguments)))


if __name__ == '__main__':
    if os.getenv('GITHUB_ACTIONS') != 'true' or os.getenv('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise RuntimeError('Requires a disposable hosted runner')
    binary = sys.argv[1]
    wayland = bool(os.getenv('WAYLAND_DISPLAY'))
    output = Path(sys.argv[2])
    output.mkdir(exist_ok=True)
    profile = Path(os.environ['OPENLESS_DATA_DIR']).resolve()
    if Path(os.environ['RUNNER_TEMP']).resolve() not in profile.parents:
        raise RuntimeError('Expected temporary speech profile')
    result = {'session': 'wayland' if wayland else 'x11', 'passed': False}
    editor = None
    with (output / 'app.log').open('w') as log:
        app = subprocess.Popen([binary, '--show'], stdout=log, stderr=log)
        try:
            wait_for(lambda: run(binary, 'ctl', 'status', '--json', stderr=subprocess.DEVNULL))
            config('local_asr_activate', request={'target': {'runtime': 'sherpa_onnx', 'modelId': 'sense-voice-small-zh'}, 'providerId': 'sherpa-onnx-local'})
            run(binary, 'ctl', 'style', 'builtin.raw')
            time.sleep(1)
            editor = subprocess.Popen(['zenity', '--entry', '--title=OpenLess focus target', '--entry-text=retained selection', '--text=Capsule focus'], stdout=subprocess.PIPE, text=True)
            if wayland:
                wait_for(lambda: 'OpenLess focus target' in run('swaymsg', '-t', 'get_tree', '-r'))
            else:
                wait_for(lambda: run('xdotool', 'search', '--onlyvisible', '--name', '^OpenLess focus target$'))
                window = run('xdotool', 'search', '--onlyvisible', '--name', '^OpenLess focus target$').splitlines()[-1]
                run('xdotool', 'windowactivate', '--sync', window)
            time.sleep(0.45)
            target = keyboard_target()
            if not target:
                raise RuntimeError('No focused editor')
            if wayland:
                if target[1] != 'OpenLess focus target':
                    raise RuntimeError('Unknown focused surface')
            elif run('xdotool', 'getactivewindow') != window:
                raise RuntimeError('The input field did not receive focus')
            before = screenshot('before')
            run(binary, 'ctl', 'start')
            check_focus()
            recording = screenshot('recording')
            from PIL import Image, ImageChops
            first = Image.open(before).convert('RGB')
            second = Image.open(recording).convert('RGB')
            w, h = first.size
            changes = ImageChops.difference(first, second).crop((w//2-225, h-172, w//2+225, h-34)).convert('L')
            result['changedPixels'] = sum(changes.histogram()[20:])
            if result['changedPixels'] < 120:
                raise RuntimeError('No visible capsule below the editor')
            run(binary, 'ctl', 'cancel')
            check_focus()
            screenshot('cancelled')
            if wayland:
                if keyboard_target() != target:
                    raise RuntimeError('Editor lost focus before submission')
                run('wtype', '-s', '250', '-P', 'Return', '-s', '100', '-p', 'Return', '-s', '250')
            else:
                run('xdotool', 'key', 'Return')
            try:
                text, _ = editor.communicate(timeout=8)
            except subprocess.TimeoutExpired:
                screenshot('submit-timeout')
                result['submitTarget'] = keyboard_target()
                raise
            returncode = editor.returncode
            editor = None
            if returncode != 0:
                raise RuntimeError(f'Editor exited with {returncode}')
            if text.rstrip('\n') != 'retained selection':
                raise RuntimeError('Cancellation changed the target text')
            result['textPreserved'] = True
            result['focusPreserved'] = True
            result['passed'] = True
        except Exception as exc:
            result['error'] = str(exc)
            raise
        finally:
            (output / 'focus.json').write_text(json.dumps(result, indent=2))
            if editor is not None:
                editor.terminate()
                editor.wait(timeout=8)
            if app.poll() is None:
                subprocess.run([binary, 'ctl', 'quit'], timeout=10, check=False)
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=8)
