"""Black-box desktop QA. Run in a disposable, unlocked, single-display account.

Requires psutil, Pillow and Tesseract (eng, optionally chi_sim). Linux needs an
X11 WM and xdotool. macOS needs pyobjc-framework-Quartz, Screen Recording and
Accessibility. Use a fresh or onboarded English or simplified Chinese profile.
--journeys is for the GPUI build on a fresh GitHub-hosted runner only.
"""
import argparse
import ctypes
import hashlib
import io
import json
import math
import os
from pathlib import Path
import re
import secrets
import signal
import statistics
import subprocess
import sys
import threading
import time
import traceback

try:
    import psutil
    from PIL import ImageChops, ImageGrab, ImageStat
except ImportError as exc:
    dependency_error = str(exc)
else:
    dependency_error = None

now = time.perf_counter
MAC = sys.platform == 'darwin'
WIN = sys.platform == 'win32'


def command(*args):
    return subprocess.check_output(args, timeout=12, text=True).strip()


class Desktop:
    def __init__(self):
        if MAC:
            import Quartz
            from AppKit import NSWorkspace, NSRunningApplication
            from Foundation import NSRunLoop, NSDate
            self.q = Quartz
            self.workspace = NSWorkspace.sharedWorkspace()
            self.running_app = NSRunningApplication
            self.run_loop = NSRunLoop.currentRunLoop()
            self.date = NSDate
            if not Quartz.CGPreflightScreenCaptureAccess() or not Quartz.CGPreflightPostEventAccess():
                raise RuntimeError('Grant Screen Recording and Accessibility to the runner')
        elif WIN:
            from ctypes import wintypes
            self.user = ctypes.windll.user32
            self.user.SetProcessDPIAware()
            self.user.GetForegroundWindow.restype = wintypes.HWND
            self.user.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
            self.user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
        else:
            if not os.getenv('DISPLAY'):
                raise RuntimeError('An interactive X11 DISPLAY is required')
            command('xdotool', 'getdisplaygeometry')

    def foreground(self):
        if WIN:
            from ctypes import wintypes
            window = self.user.GetForegroundWindow()
            rect = wintypes.RECT()
            owner = wintypes.DWORD()
            self.user.GetWindowThreadProcessId(window, ctypes.byref(owner))
            if window and self.user.GetWindowRect(window, ctypes.byref(rect)):
                rect.left = max(0, rect.left)
                rect.top = max(0, rect.top)
                rect.right = min(rect.right, self.user.GetSystemMetrics(0))
                rect.bottom = min(rect.bottom, self.user.GetSystemMetrics(1))
                work = wintypes.RECT()
                if self.user.SystemParametersInfoW(0x0030, 0, ctypes.byref(work), 0):
                    rect.bottom = min(rect.bottom, work.bottom)
                return owner.value, (rect.left, rect.top, rect.right-rect.left, rect.bottom-rect.top)
        elif MAC:
            q = self.q
            # NSWorkspace refreshes its active application on the main run loop.
            self.run_loop.runUntilDate_(self.date.dateWithTimeIntervalSinceNow_(0.005))
            active = self.workspace.frontmostApplication()
            if not active:
                return None, None
            pid = active.processIdentifier()
            for row in q.CGWindowListCopyWindowInfo(q.kCGWindowListOptionOnScreenOnly, 0):
                if (row['kCGWindowOwnerPID'] == pid and row['kCGWindowLayer'] == 0
                        and row['kCGWindowAlpha'] > 0):
                    box = row['kCGWindowBounds']
                    if box['Width'] > 1 and box['Height'] > 1:
                        return pid, tuple(round(box[k]) for k in ('X', 'Y', 'Width', 'Height'))
            return pid, None
        else:
            try:
                window = command('xdotool', 'getactivewindow')
                pid = int(command('xdotool', 'getwindowpid', window))
                geometry = command('xdotool', 'getwindowgeometry', '--shell', window)
                fields = dict(line.split('=', 1) for line in geometry.splitlines())
                return pid, tuple(int(fields[k]) for k in ('X', 'Y', 'WIDTH', 'HEIGHT'))
            except (subprocess.CalledProcessError, ValueError):
                pass
        return None, None

    def activate_mac_window(self, pid):
        app = self.running_app.runningApplicationWithProcessIdentifier_(pid)
        if app and not app.isActive():
            return bool(app.activateWithOptions_(0))
        return False

    def capture(self, box):
        x, y, w, h = box
        display = None if WIN or MAC else os.environ['DISPLAY']
        return ImageGrab.grab((x, y, x+w, y+h), xdisplay=display).convert('RGB')

    def key(self, opening):
        if MAC:
            q = self.q
            for down in (True, False):
                event = q.CGEventCreateKeyboardEvent(None, 43 if opening else 53, down)
                q.CGEventSetFlags(event, q.kCGEventFlagMaskCommand if opening else 0)
                q.CGEventPost(q.kCGHIDEventTap, event)
        elif WIN:
            keys = [0x11, 0xBC] if opening else [0x1B]
            for key in keys:
                self.user.keybd_event(key, 0, 0, 0)
            for key in reversed(keys):
                self.user.keybd_event(key, 0, 2, 0)
        else:
            command('xdotool', 'key', '--clearmodifiers', 'ctrl+comma' if opening else 'Escape')

    def click(self, x, y):
        if MAC:
            q = self.q
            for kind in (q.kCGEventMouseMoved, q.kCGEventLeftMouseDown, q.kCGEventLeftMouseUp):
                event = q.CGEventCreateMouseEvent(None, kind, (x, y), q.kCGMouseButtonLeft)
                q.CGEventPost(q.kCGHIDEventTap, event)
        elif WIN:
            self.user.SetCursorPos(x, y)
            for flag in (2, 4):
                self.user.mouse_event(flag, 0, 0, 0, 0)
        else:
            command('xdotool', 'mousemove', str(x), str(y), 'click', '1')

    def type_word(self, text):
        if MAC:
            q = self.q
            for letter in text:
                for down in (True, False):
                    event = q.CGEventCreateKeyboardEvent(None, 0, down)
                    q.CGEventKeyboardSetUnicodeString(event, 1, letter)
                    q.CGEventPost(q.kCGHIDEventTap, event)
                time.sleep(0.03)
        elif WIN:
            for letter in text:
                key = ord(letter.upper())
                self.user.keybd_event(key, 0, 0, 0)
                self.user.keybd_event(key, 0, 2, 0)
                time.sleep(0.03)
        else:
            command('xdotool', 'type', '--clearmodifiers', '--delay', '30', text)


def journey_environment():
    if os.getenv('GITHUB_ACTIONS') != 'true' or os.getenv('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise RuntimeError('--journeys requires a disposable GitHub-hosted runner')
    root = Path(os.environ['RUNNER_TEMP']).resolve(strict=True)
    directory = Path(os.environ['OPENLESS_DATA_DIR'])
    profile = directory.resolve()
    if (not directory.is_absolute() or directory.is_symlink() or root not in profile.parents
            or (profile.exists() and any(profile.iterdir()))):
        raise RuntimeError('OPENLESS_DATA_DIR must be a fresh directory under RUNNER_TEMP')
    profile.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    if WIN:
        env['APPDATA'] = str(profile)
    if MAC:
        # Native builds may use Application Support even with OPENLESS_DATA_DIR.
        support = Path.home() / 'Library/Application Support'
        if any('openless' in p.name.lower() for p in support.iterdir()):
            raise RuntimeError('Existing OpenLess profile in macOS Application Support')
    # The marketplace reads its catalog on entry. Keep proxy-aware clients offline.
    for key in ('http_proxy', 'https_proxy', 'all_proxy'):
        env[key] = env[key.upper()] = 'http://127.0.0.1:1'
    env['no_proxy'] = env['NO_PROXY'] = 'localhost,127.0.0.1,::1'
    return env


def sanitized_tail(data):
    text = data.decode('utf8', 'replace')
    text = re.sub(r'\x1b\[[0-9;]*[A-Za-z]', '', text)
    text = re.sub(r'(?i)\b[a-z][\w+.-]*://\S+|[\w.+-]{1,128}@[\w.-]+', '[redacted]', text)
    text = re.sub(r'(?i)(?:/Users/|/home/|[a-z]:\\Users\\)[^/\\\s]+', '[home]', text)
    private = re.compile(
        r'authorization|bearer|cookie|password|passwd|token|secret|api[_ -]?key|credential|'
        r'transcript|prompt|clipboard|private key|session[_ -]?id|sk-', re.I)
    text = '\n'.join('[redacted line]' if private.search(line) else line
                     for line in text.splitlines())
    text = re.sub(r'[\w+/=-]{28,}', '[redacted]', text)
    return text.encode('utf8')[-8192:].decode('utf8', 'ignore') or '[empty stderr]\n'


class Tree:
    def __init__(self, binary, output, env=None):
        self.started = now()
        self.child = subprocess.Popen([str(binary)], cwd=binary.parent, stdin=subprocess.DEVNULL,
                                      stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, env=env)
        self.stderr = bytearray()
        self.reader = threading.Thread(target=self.drain_stderr, daemon=True)
        self.reader.start()
        try:
            self.root = psutil.Process(self.child.pid)
        except Exception:
            self.child.kill()
            self.child.wait()
            self.save_stderr(output)
            raise
        self.known = {self.root}
        self.cpu = {}
        self.previous = self.started

    def drain_stderr(self):
        with self.child.stderr as stream:
            while chunk := stream.read1(4096):
                self.stderr.extend(chunk)
                del self.stderr[:-16384]

    def save_stderr(self, output):
        self.reader.join(timeout=2)
        (output / 'stderr.txt').write_bytes(sanitized_tail(bytes(self.stderr)).encode('utf8'))

    def sample(self):
        if self.child.poll() is not None:
            raise RuntimeError(f'Application exited with {self.child.returncode}')
        self.known.update(self.root.children(recursive=True))
        rss = 0
        cpu_seconds = 0
        active = set()
        for process in self.known:
            try:
                if not process.is_running():
                    continue
                times = process.cpu_times()
                rss += process.memory_info().rss
                total = times.user + times.system
                cpu_seconds += max(0, total - self.cpu.get(process, 0))
                self.cpu[process] = total
                active.add(process.pid)
            except psutil.NoSuchProcess:
                continue
        current = now()
        elapsed = current - self.previous
        self.previous = current
        return dict(pids=sorted(active), rss_bytes=rss, interval_s=elapsed,
                    cpu_s=cpu_seconds, cpu_pct_one_core=100*cpu_seconds/elapsed)

    def stop(self):
        try:
            self.known.update(self.root.children(recursive=True))
        except psutil.NoSuchProcess:
            pass
        for action in ('terminate', 'kill'):
            for process in self.known:
                try:
                    getattr(process, action)()
                except psutil.NoSuchProcess:
                    pass
            _, alive = psutil.wait_procs(self.known, timeout=4)
            if not alive:
                return
        raise RuntimeError(f'Processes survived cleanup: {[p.pid for p in alive]}')


def ocr(image, lang, psm=11):
    buffer = io.BytesIO()
    image.convert('L').resize((image.width*2, image.height*2)).save(buffer, 'PNG')
    data = subprocess.check_output(['tesseract', 'stdin', 'stdout', '-l', lang, '--psm', str(psm), 'tsv'],
                                   input=buffer.getvalue(), timeout=20).decode('utf8')
    words = []
    for line in data.splitlines()[1:]:
        row = line.split('\t', 11)
        if len(row) == 12 and row[11].strip():
            x, y, w, h = map(int, row[6:10])
            words.append((row[11].lower(), (x+w/2)/(2*image.width), (y+h/2)/(2*image.height)))
    return words


def dashboard_labels(words):
    text = re.sub(r'[\W_]', '', ''.join(word for word, _, _ in words))
    patterns = ('overview|概览', 'characterstoday|今日字数', 'totalduration|总时长',
                'avgpersegment|平均时长', 'totalrecords|总记录', 'recenttranscripts|最近记录',
                'nodictationsyet|暂无听写', 'last7days|近7天')
    return [pattern.split('|')[0] for pattern in patterns if re.search(pattern, text)]


def prompt(words):
    text = re.sub(r'[^\w]', '', ''.join(word for word, _, _ in words))
    if re.search(r'setupspeechproviders|设置语音提供商|noasrorllm|还没有配置asr', text):
        return 'providers'
    if re.search(r'explorefirst|先去看看|这里是openless|hithisisopenless|welcometoopenless|setuplater|稍后配置', text):
        return 'welcome'
    return None


def inline_settings(words):
    text = ''.join(word for word, u, _ in words if u > 0.16)
    return all(re.search(pattern, text) for pattern in
               ('theme|主题', 'light|浅色', 'dark|深色', 'language|语言|followsystem|跟随系统'))


def matches(words, state):
    if prompt(words):
        return False
    text = ''.join(word for word, _, _ in words)
    labels = {
        'home': ('overview|概览', 'history|历史', 'dictionary|词库', 'tools|工具'),
        'settings': ('general|通用', 'shortcuts|快捷键', 'appearance|外观', 'permissions|权限', 'advanced|高级'),
        'appearance': ('theme|主题', 'light|浅色', 'dark|深色', 'heatmap|热力图', 'language|语言'),
    }
    def count(group):
        return sum(bool(re.search(pattern, text)) for pattern in labels[group])
    if state == 'home':
        markers = dashboard_labels(words)
        dashboard = len(markers) >= 3 or ('overview' in markers and len(markers) >= 2)
        return (dashboard or count('home') >= 2) and count('settings') < 3 and not inline_settings(words)
    if state == 'settings' and inline_settings(words):
        return True
    return count('settings') >= 3 and (state == 'settings' or count('appearance') >= 2)


def delta(first, second):
    diff = ImageChops.difference(first, second).convert('L')
    return sum(diff.histogram()[24:]) / (diff.width * diff.height)


def normalized(text):
    return re.sub(r'[\W_]', '', text.lower())


def locate(words, labels):
    """Match adjacent words on one line, retaining the actual click location."""
    for index, (_, x, y) in enumerate(words):
        phrase = ''
        for word, right, row in words[index:index+6]:
            if abs(row-y) > 0.017 or right < x:
                break
            phrase += normalized(word)
            if phrase in labels:
                return (x+right)/2, (y+row)/2
    return None


class Journeys:
    """Only drive navigation and a local dictionary entry in the disposable profile."""

    def __init__(self, run):
        self.run = run
        self.desktop = run.desktop
        self.results = run.report['journeys']
        self.out = run.args.out
        self.word = 'cedar' + ''.join(secrets.choice('abcdefghkmnprstuvwxz') for _ in range(6))

    def snapshot(self, suffix=''):
        self.run.check_window()
        image = self.desktop.capture(self.run.box)
        self.run.check_window()
        path = self.out / f'journey-{self.name}{suffix}.png'
        image.save(path)
        self.files.append(path.name)
        return image

    def click(self, point):
        self.run.check_window()
        x, y, w, h = self.run.box
        self.desktop.click(round(x+point[0]*w), round(y+point[1]*h))
        time.sleep(0.45)

    def read(self, image, region, psm):
        # Region coordinates are in screenshot pixels. Return normalized window points.
        left, top, right, bottom = region
        words = ocr(image.crop(region), self.run.lang, psm)
        return [(word, (left+x*(right-left))/image.width, (top+y*(bottom-top))/image.height)
                for word, x, y in words]

    def find(self, image, labels, region):
        for psm in (11, 6):
            point = locate(self.read(image, region, psm), labels)
            if point:
                return point
        raise RuntimeError(f'Control not found: {labels[0]}')

    def sidebar(self, image, labels):
        return self.find(image, labels, (0, 0, self.divider, image.height))

    def title(self, image, labels):
        # Exclude the sidebar so a visible link cannot validate its own destination.
        region = (self.divider, 0, min(image.width, self.divider+550), min(105, image.height))
        for psm in (11, 6):
            words = self.read(image, region, psm)
            if locate(words, labels):
                return
        raise RuntimeError(f'Main heading not found: {labels[0]}')

    def destination(self, labels):
        for attempt in range(1, 4):
            image = self.snapshot(f'-target-{attempt}')
            try:
                self.title(image, labels)
                return image
            except RuntimeError:
                if attempt == 3:
                    raise
                time.sleep(0.5)

    def page(self, link, heading=None):
        image = self.snapshot('-before')
        self.click(self.sidebar(image, link))
        return self.destination(heading or link)

    def settings(self, link, heading):
        image = self.page(('settings', '设置'))
        self.click(self.find(image, link, (self.divider, 55, image.width, min(image.height, 300))))
        if heading:
            self.destination(heading)
        else:
            guide = self.snapshot('-guide')
            if prompt(ocr(guide, self.run.lang)) != 'welcome':
                raise RuntimeError('Reopened guide did not display welcome')
            self.run.check_window()
            self.desktop.key(False)
            time.sleep(0.55)
            self.destination(('overview', '概览', 'settings', '设置'))

    def group(self, group, child):
        image = self.snapshot('-before')
        try:
            self.sidebar(image, child)
        except RuntimeError:
            self.click(self.sidebar(image, group))
            image = self.snapshot('-expanded')
            self.sidebar(image, child)

    def add_word(self):
        image = self.page(('dictionary', '词典'))
        region = (self.divider, 55, image.width, min(image.height, 220))
        add = self.find(image, ('add', '添加'), region)
        if add[0] < 0.65:
            raise RuntimeError('Cannot locate the right-aligned dictionary Add button')
        self.click((0.5, add[1]))
        self.run.check_window()
        self.desktop.type_word(self.word)
        time.sleep(0.35)
        typed = self.snapshot('-typed')
        self.title(typed, ('dictionary', '词典'))
        self.find(typed, (self.word,), region)
        self.click(self.find(typed, ('add', '添加'), region))
        self.snapshot('-submitted')
        # Reopen to distinguish a saved row from text still in the editor.
        self.page(('history', '历史'))
        saved = self.page(('dictionary', '词典'))
        self.find(saved, (self.word,), (self.divider, int(add[1]*image.height)+18,
                                       image.width, image.height))

    def step(self, name, action, *args):
        self.name = f'{len(self.results)+1:02}-{name}'
        self.files = []
        result = dict(name=name, status='failed', screenshots=self.files)
        try:
            action(*args)
            result['status'] = 'passed'
        except InterruptedError:
            raise
        except Exception as exc:
            result['error'] = f'{type(exc).__name__}: {exc}'
            try:
                self.snapshot('-failure')
            except Exception as capture_error:
                result['capture_error'] = str(capture_error)
        self.results.append(result)
        self.run.record('journey', result)
        print(self.name, result['status'], result.get('error', ''), flush=True)

    def execute(self):
        self.divider = 248
        self.step('services', self.settings, ('aimodels', 'ai与模型'), ('aimodels', 'ai与模型'))
        self.step('models', self.settings, ('localmodels', '本地模型'), ('localmodels', '本地模型'))
        self.step('sync', self.settings, ('cloudservices', '云服务'), ('encryptedcloudsync', '加密云同步'))
        self.step('history', self.page, ('history', '历史'))
        self.step('dictionary', self.page, ('dictionary', '词典'))
        self.step('dictionary-add', self.add_word)
        self.step('style-group', self.group, ('style', '风格'), ('marketplace', '风格市场'))
        self.step('styles', self.page, ('style', '风格', 'polishmode', '润色模式'), ('outputstyle', '输出风格', 'stylepacks', '风格包'))
        self.step('automatic-styles', self.page, ('automaticstyles', '自动风格'))
        self.step('marketplace', self.page, ('marketplace', '风格市场'), ('stylepackmarketplace', '风格包市场'))
        self.step('tools-group', self.group, ('tools', '工具'), ('translation', '翻译'))
        self.step('ask', self.page, ('ask', '随便问'))
        self.step('corrections', self.page, ('corrections', '纠正规则'))
        self.step('translation', self.page, ('translation', '翻译'))
        self.step('quick-notes', self.page, ('quicknotes', '速记'))
        self.step('usage', self.page, ('usage', '用量'))
        self.step('overview', self.page, ('overview', '概览'))
        self.step('guide', self.settings, ('gettingstartedguide', '重新打开入门引导'), None)
        failed = [entry['name'] for entry in self.results if entry['status'] != 'passed']
        if failed:
            raise RuntimeError('Failed journeys: ' + ', '.join(failed))


class Run:
    def __init__(self, args, report):
        self.args = args
        self.report = report
        self.desktop = Desktop()
        languages = command('tesseract', '--list-langs').splitlines()
        if 'eng' not in languages:
            raise RuntimeError('Missing Tesseract eng language data')
        self.lang = 'eng'
        self.chinese = 'chi_sim' in languages
        report['ocr'] = self.lang

    def sample(self, phase):
        sample = self.tree.sample()
        sample.update(launch=self.index, phase=phase, since_start_s=now()-self.tree.started)
        self.report['samples'].append(sample)
        self.record('sample', sample)
        return sample['pids']

    def record(self, kind, data):
        entry = dict(kind=kind, launch=self.index, since_start_s=now()-self.tree.started, data=data)
        with (self.args.out / 'raw.jsonl').open('a', encoding='utf8') as stream:
            print(json.dumps(entry), file=stream)

    def check_window(self):
        owner, box = self.desktop.foreground()
        if owner != self.owner or box != self.box or not self.tree.root.is_running():
            raise RuntimeError(f'Foreground changed: {owner}, {box}')

    def verify(self, name, state, allow_prompt=False):
        deadline = now() + (20 if allow_prompt else 8)
        for attempt in range(1, 9):
            self.check_window()
            image = self.desktop.capture(self.box)
            captured_ms = 1000*(now()-self.tree.started)
            filename = 'first' if name == 'startup-0' else f'{name}-{attempt}'
            path = self.args.out / f'{self.index:02}-{filename}.png'
            words = ocr(image, self.lang)
            if not prompt(words) and not matches(words, state):
                # Sparse text can omit the sidebar, especially beside icons.
                block = ocr(image, self.lang, psm=6)
                if prompt(block) or matches(block, state):
                    words = block
            if self.chinese and self.lang == 'eng' and not prompt(words) and not matches(words, state):
                bilingual = ocr(image, 'eng+chi_sim')
                if prompt(bilingual) or matches(bilingual, state):
                    self.lang = self.report['ocr'] = 'eng+chi_sim'
                    words = bilingual
            detected = prompt(words) or (state if matches(words, state) else 'unknown')
            self.check_window()
            if detected != 'unknown' or not allow_prompt:
                image.save(path)
                self.report['last_capture'] = path.name
            else:
                path = None
            self.record('capture', dict(file=path.name if path else None, expected=state, detected=detected,
                                        captured_ms=captured_ms, word_count=len(words),
                                        dashboard_labels=dashboard_labels(words)))
            if detected == state or (allow_prompt and detected in ('welcome', 'providers')):
                if name == 'startup-0':
                    self.report['window_ms'].append(captured_ms)
                    self.report['bounds'].append(self.box)
                    self.record('first', dict(bounds=self.box, window_ms=captured_ms, file=path.name))
                self.report['verified'].append(path.name)
                return image, words
            if now() >= deadline:
                break
            time.sleep(0.45)
        raise RuntimeError(f'Could not verify {state} at {name} after {attempt} captures; last state {detected}')

    def reach_home(self):
        attempted = set()
        for step in range(5):
            _, words = self.verify(f'startup-{step}', 'home', allow_prompt=True)
            screen = prompt(words)
            if not screen:
                return
            # A welcome paragraph can also contain “later”. Only click the
            # actual skip control, never the explanatory sentence.
            action = 'escape'
            target = None
            for i, (word, u, v) in enumerate(words):
                if screen == 'providers' and word.strip('.,') in ('later', '稍后', '稍'):
                    target = (u, v)
                    action = 'later'
                    break
                if screen == 'welcome' and u > 0.6 and v < 0.3 and word in ('explore', '先去看看', '先'):
                    target = (u, v)
                    action = 'explore'
                    break
                if screen == 'welcome' and ('welcome', 'escape') in attempted:
                    phrase = ''.join(w for w, _, y in words[i:i+4] if abs(y-v) < 0.02)
                    if phrase.startswith(('setuplater', '稍后配置')):
                        action, target = 'set-up-later', (u, v)
                        break
            if (screen, action) in attempted:
                action, target = 'escape', None
            if (screen, action) in attempted:
                raise RuntimeError(f'{screen} still visible after dismissal')
            attempted.add((screen, action))
            self.record('dismiss', dict(screen=screen, action=action))
            self.check_window()
            if target:
                x, y, w, h = self.box
                self.desktop.click(round(x+target[0]*w), round(y+target[1]*h))
            else:
                self.desktop.key(False)
            time.sleep(0.65)
        raise RuntimeError('Startup did not settle on the home screen')

    def launch(self):
        deadline = now()+45
        activation_requested = False
        previous = None
        while now() < deadline:
            pids = self.sample('launch')
            owner, box = self.desktop.foreground()
            if (owner, box) != previous:
                self.record('foreground', dict(pid=owner, bounds=box, owned=owner in pids))
                previous = owner, box
            if MAC and owner not in pids and not activation_requested and now()-self.tree.started > 2:
                activation_requested = self.desktop.activate_mac_window(self.tree.root.pid)
            if owner in pids and box and box[2] >= 480 and box[3] >= 320:
                self.owner, self.box = owner, box
                image = self.desktop.capture(box)
                body = image.crop((16, 44, image.width-16, image.height-18))
                if ImageStat.Stat(body.convert('L')).stddev[0] > 3:
                    if self.desktop.foreground() != (owner, box):
                        continue
                    break
            time.sleep(0.08)
        else:
            raise RuntimeError(f'No visible foreground application window, last observation {owner}, {box}')
        self.reach_home()
        self.sample('home')
        time.sleep(1)
        self.sample('idle')

    def interact(self, cycle):
        inline = False
        for opening, state in ((True, 'settings'), (False, 'home')):
            self.check_window()
            before = self.desktop.capture(self.box)
            self.sample('before_'+state)
            self.check_window()
            start = now()
            self.desktop.key(opening)
            while now()-start < 6:
                frame = self.desktop.capture(self.box)
                observed = now()
                if delta(before, frame) > 0.025:
                    break
                time.sleep(0.02)
            else:
                self.check_window()
                frame.save(self.args.out / f'failed-{cycle}-{state}.png')
                raise RuntimeError(f'No visible response to {state} shortcut')
            time.sleep(0.4)
            self.sample('transition_'+state)
            image, words = self.verify(f'{cycle:02}-{state}', state)
            self.report['interactions'].append(dict(cycle=cycle, action=state, first_change_ms=1000*(observed-start)))
            self.record('interaction', self.report['interactions'][-1])
            if opening and cycle == 1:
                inline = inline_settings(words)
                if inline:
                    self.record('settings_layout', 'inline theme controls')
                    continue
                for word, u, v in words:
                    if ('appearance' in word or word.startswith('外')) and u < 0.5:
                        x, y, w, h = self.box
                        self.check_window()
                        self.desktop.click(round(x+u*w), round(y+v*h))
                        time.sleep(0.45)
                        after, _ = self.verify('appearance', 'appearance')
                        if delta(image, after) < 0.005:
                            raise RuntimeError('Mouse click did not change settings content')
                        break
                else:
                    raise RuntimeError('Appearance navigation label not located')
            elif not opening and inline:
                for word, u, v in words:
                    if u < 0.32 and v > 0.5 and word in ('settings', '设置', '设'):
                        self.check_window()
                        x, y, w, h = self.box
                        self.desktop.click(round(x+u*w), round(y+v*h))
                        time.sleep(0.45)
                        self.verify('mouse-settings', 'settings')
                        self.check_window()
                        self.desktop.key(False)
                        time.sleep(0.45)
                        self.verify('mouse-return', 'home')
                        break
                else:
                    raise RuntimeError('Settings sidebar button not located')

    def execute(self):
        full = self.args.suite == 'full'
        launches = 10 if full else 1
        env = journey_environment() if self.args.journeys else None
        for self.index in range(1, launches+1):
            self.tree = Tree(self.args.bin, self.args.out, env)
            completed = False
            try:
                self.launch()
                if self.index == launches:
                    for cycle in range(1, 31 if full else 2):
                        self.interact(cycle)
                    self.check_window()
                    self.sample('finished')
                    if self.args.journeys:
                        Journeys(self).execute()
                completed = True
            except (Exception, KeyboardInterrupt):
                try:
                    owner, box = self.desktop.foreground()
                    if box and owner in {p.pid for p in self.tree.known if p.is_running()}:
                        self.desktop.capture(box).save(self.args.out / 'failure.png')
                except Exception as exc:
                    self.report['failure_capture_error'] = str(exc)
                raise
            finally:
                try:
                    self.tree.stop()
                except Exception:
                    completed = False
                    raise
                finally:
                    if not completed:
                        self.tree.save_stderr(self.args.out)


def summary(values):
    return dict(n=len(values), median=statistics.median(values),
                p95=sorted(values)[math.ceil(0.95*len(values))-1], peak=max(values))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--suite', choices=('smoke', 'full'), required=True)
    parser.add_argument('--journeys', action='store_true', help='GPUI only: exercise UI in a fresh cloud profile')
    args = parser.parse_args()
    if not args.bin.is_absolute() or not args.bin.is_file() or not os.access(args.bin, os.X_OK):
        parser.error('--bin must be an absolute executable file')
    args.out.mkdir(parents=True, exist_ok=True)
    if any(args.out.iterdir()):
        parser.error('--out must be empty')
    report = dict(status='failed', suite=args.suite, platform=sys.platform, binary=str(args.bin),
                  startup='fresh process to first OCR-confirmed foreground screenshot; OS caches retained',
                  timing='shortcut to first >2.5% changed pixels, followed by OCR verification',
                  samples=[], window_ms=[], bounds=[], verified=[], interactions=[], metrics={}, journeys=[])
    def interrupt(sig, frame):
        raise InterruptedError(f'signal {sig}')
    signal.signal(signal.SIGTERM, interrupt)
    try:
        if dependency_error:
            raise RuntimeError(dependency_error)
        Run(args, report).execute()
        digest = hashlib.sha256()
        with args.bin.open('rb') as binary:
            for chunk in iter(lambda: binary.read(1024*1024), b''):
                digest.update(chunk)
        report['binary_sha256'] = digest.hexdigest()
        report['status'] = 'passed'
    except (Exception, KeyboardInterrupt) as exc:
        report['error'] = f'{type(exc).__name__}: {exc}'
        (args.out / 'failure.txt').write_text(traceback.format_exc(), encoding='utf8')
    finally:
        series = {'window_ms': report['window_ms']}
        for action in ('settings', 'home'):
            series[action+'_ms'] = [i['first_change_ms'] for i in report['interactions'] if i['action'] == action]
        for sample in report['samples']:
            for key in ('cpu_pct_one_core', 'rss_bytes'):
                if key == 'cpu_pct_one_core' and sample['interval_s'] < 0.05:
                    continue
                series.setdefault(sample['phase']+'_'+key, []).append(sample[key])
        report['metrics'] = {key: summary(values) for key, values in series.items() if values}
        (args.out / 'report.json').write_text(json.dumps(report, indent=2), encoding='utf8')
        print(report['status'], report.get('error', ''), args.out / 'report.json', flush=True)
    return int(report['status'] != 'passed')


if __name__ == '__main__':
    sys.exit(main())
