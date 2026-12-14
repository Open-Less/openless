"""Black-box desktop QA. Run in a disposable, unlocked, single-display account.

Requires psutil, Pillow and either Tesseract or native macOS Vision. Linux needs
an X11 WM and xdotool. macOS needs pyobjc-framework-Quartz, Screen Recording and
Accessibility. Use a fresh or onboarded English or simplified Chinese profile.
--journeys is for the GPUI build on a fresh GitHub-hosted runner only.
--legacy-egui selects the Linux 6b7871a75 published build's pointer navigation.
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
import shutil
import signal
import statistics
import subprocess
import sys
import threading
import time
import traceback

try:
    import psutil
    from PIL import ImageChops, ImageGrab, ImageOps, ImageStat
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
                info = subprocess.check_output(
                    ['xwininfo', '-id', str(window), '-stats'],
                    text=True,
                    timeout=5,
                    env={**os.environ, 'LC_ALL': 'C'},
                )
                def xfield(name):
                    m = re.search(rf'^\s*{re.escape(name)}:\s*(-?\d+)', info, re.MULTILINE)
                    if not m:
                        raise ValueError(f'Missing X11 field: {name}')
                    return int(m.group(1))
                border = xfield('Border width')
                return pid, (
                    xfield('Absolute upper-left X') + border,
                    xfield('Absolute upper-left Y') + border,
                    xfield('Width'),
                    xfield('Height'),
                )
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
            # The macOS input context resolves the hardware key before insertText.
            # Hosted runners use the ANSI layout, and fixtures use lowercase ASCII.
            codes = dict(zip('abcdefghijklmnopqrstuvwxyz', (
                0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46,
                45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6,
            )))
            source = q.CGEventSourceCreate(q.kCGEventSourceStateHIDSystemState)
            for letter in text:
                for down in (True, False):
                    event = q.CGEventCreateKeyboardEvent(source, codes[letter], down)
                    q.CGEventSetFlags(event, 0)
                    q.CGEventPost(q.kCGHIDEventTap, event)
                    time.sleep(0.025)
        elif WIN:
            for letter in text:
                key = ord(letter.upper())
                self.user.keybd_event(key, 0, 0, 0)
                self.user.keybd_event(key, 0, 2, 0)
                time.sleep(0.03)
        else:
            command('xdotool', 'type', '--clearmodifiers', '--delay', '30', text)


def journey_environment():
    hosted = os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted'
    if 'RUNNER_ENVIRONMENT' not in os.environ:
        hosted = bool(os.getenv('ImageOS') and os.getenv('ImageVersion'))
    if os.getenv('GITHUB_ACTIONS') != 'true' or not hosted:
        raise RuntimeError('--journeys requires a disposable GitHub-hosted runner')
    root = Path(os.environ['RUNNER_TEMP']).resolve(strict=True)
    directory = Path(os.environ['OPENLESS_DATA_DIR'])
    profile = directory.resolve()
    if (not directory.is_absolute() or directory.is_symlink() or root not in profile.parents
            or (profile.exists() and any(profile.iterdir()))):
        raise RuntimeError('OPENLESS_DATA_DIR must be a fresh directory under RUNNER_TEMP')
    profile.mkdir(mode=0o700, parents=True, exist_ok=True)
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


def vision_words(image):
    import objc
    import Foundation
    import Vision

    with objc.autorelease_pool():
        buffer = io.BytesIO()
        image.save(buffer, 'PNG')
        png = buffer.getvalue()
        data = Foundation.NSData.dataWithBytes_length_(png, len(png))
        handler = Vision.VNImageRequestHandler.alloc().initWithData_options_(data, {})
        request = Vision.VNRecognizeTextRequest.alloc().init()
        request.setRecognitionLanguages_(['en-US', 'zh-Hans'])
        request.setUsesLanguageCorrection_(False)
        request.setUsesCPUOnly_(True)
        ok, error = handler.performRequests_error_([request], None)
        if not ok:
            raise RuntimeError(f'Vision text recognition failed: {error}')
        words = []
        for observation in request.results() or ():
            candidates = observation.topCandidates_(1)
            if not candidates:
                continue
            candidate = candidates[0]
            raw = str(candidate.string())
            fallback = observation.boundingBox()
            for item in re.finditer(r'\S+', raw):
                start = len(raw[:item.start()].encode('utf-16-le')) // 2
                length = len(item.group().encode('utf-16-le')) // 2
                box, _ = candidate.boundingBoxForRange_error_(
                    Foundation.NSMakeRange(start, length),
                    None,
                )
                if box is not None:
                    rect = box.boundingBox()
                    cx = rect.origin.x + rect.size.width / 2
                    cy = 1 - rect.origin.y - rect.size.height / 2
                else:
                    ratio = (item.start() + item.end()) / (2 * len(raw))
                    cx = fallback.origin.x + ratio * fallback.size.width
                    cy = 1 - fallback.origin.y - fallback.size.height / 2
                words.append((item.group().lower(), cx, cy))
        return words


def ocr(image, lang, psm=11):
    if lang == 'vision':
        return vision_words(image)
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
    if 'inputmethodunavailable' in text or 'fcitx5dbusserviceisunavailable' in text:
        return 'input-method-unavailable'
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
        'home': ('overview|概览', 'history|历史', 'dictionary|词库|词典', 'tools|工具'),
        'settings': ('general|通用', 'shortcuts|快捷键', 'appearance|外观', 'permissions|权限', 'advanced|高级|experiments|实验与扩展'),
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


SECTIONS = {
    'general': ('general', '通用'),
    'shortcuts': ('shortcuts', '快捷键'),
    'services': ('aimodels', 'almodels', 'ai与模型'),
    'sync': ('cloudservices', '云服务'),
    'appearance': ('appearancelanguage', '外观与语言'),
    'privacy': ('permissionsdata', '权限与数据'),
    'advanced': ('advancedfeatures', '高级功能'),
    'about': ('aboutupdates', '关于与更新'),
}
BACK = ('backtoapp', '返回应用', 'back', '返回')
MODELS = ('localmodels', '本地模型')
GUIDE = ('gettingstartedguide', 'runthegettingstartedguide', '重新打开入门引导')


def locate(words, labels):
    """Match adjacent words on one line, retaining the actual click location."""
    for index, (_, x, y) in enumerate(words):
        phrase = ''
        for word, right, row in words[index:index+8]:
            if abs(row-y) > 0.02 or right < x:
                break
            phrase += normalized(word)
            if phrase in labels:
                return (x+right)/2, (y+row)/2
    return None


class WindowControls:
    def __init__(self, run):
        self.run = run
        self.desktop = run.desktop
        self.out = run.args.out

    def press(self, point):
        self.run.check_window()
        x, y, w, h = self.run.box
        self.desktop.click(round(x+point[0]*w), round(y+point[1]*h))

    def read(self, image, region, psm, invert=False):
        # Region coordinates are in screenshot pixels. Return normalized window points.
        left, top, right, bottom = region
        crop = image.crop(region)
        words = ocr(ImageOps.invert(crop) if invert else crop, self.run.lang, psm)
        return [(word, (left+x*(right-left))/image.width, (top+y*(bottom-top))/image.height)
                for word, x, y in words]

    def find(self, image, labels, region):
        modes = (11, 6, 7) if region[3]-region[1] <= 75 else (11, 6)
        for psm in modes:
            point = locate(self.read(image, region, psm), labels)
            if point:
                return point
        raise RuntimeError(f'Control not found: {labels[0]}')


class Journeys(WindowControls):
    """Only drive navigation and a local dictionary entry in the disposable profile."""

    def __init__(self, run):
        super().__init__(run)
        self.results = run.report['journeys']
        self.word = (
            secrets.choice(('cedar', 'maple', 'birch', 'aspen'))
            + secrets.choice(('harbor', 'valley', 'meadow', 'forest', 'bridge', 'garden', 'summit', 'canyon'))
        )
        self.divider = 248
        self.header_bottom = 128 if WIN or MAC else 112

    def snapshot(self, suffix=''):
        self.run.check_window()
        image = self.desktop.capture(self.run.box)
        self.run.check_window()
        path = self.out / f'journey-{self.name}-{len(self.files)+1:02}{suffix}.png'
        image.save(path)
        self.files.append(path.name)
        return image

    def click(self, point):
        self.press(point)
        time.sleep(0.45)

    def filled_button(self, image, labels, region):
        for psm in (11, 6):
            for invert in (False, True):
                point = locate(self.read(image, region, psm, invert), labels)
                if point:
                    return point
        crop = image.crop(region)
        enlarged = crop.resize((crop.width * 2, crop.height * 2))
        left, top, right, bottom = region
        w, h = image.size
        for candidate in (ImageOps.invert(enlarged.convert('RGB')), enlarged.convert('RGB')):
            for psm in (6, 11, 7):
                point = locate(ocr(candidate, self.run.lang, psm), labels)
                if point:
                    return ((left + point[0] * (right - left)) / w,
                            (top + point[1] * (bottom - top)) / h)
        raise RuntimeError(f'Button not found: {labels[0]}')

    def sidebar(self, image, labels, top=0):
        return self.find(image, labels, (0, top, self.divider, image.height))

    def title(self, image, labels, divider=248):
        # Exclude the sidebar so a visible link cannot validate its own destination.
        region = (divider, 0, min(image.width, divider+550), self.header_bottom)
        for psm in (11, 6):
            words = self.read(image, region, psm)
            if locate(words, labels):
                return
        raise RuntimeError(f'Main heading not found: {labels[0]}')

    def destination(self, labels, divider=248):
        for attempt in range(1, 4):
            image = self.snapshot(f'-target-{attempt}')
            try:
                self.title(image, labels, divider)
                return image
            except RuntimeError:
                if attempt == 3:
                    raise
                time.sleep(0.5)

    def page(self, link, heading=None):
        image = self.snapshot('-before')
        self.click(self.sidebar(image, link))
        return self.destination(heading or link)

    def settings_link(self, image, labels, divider):
        if labels == MODELS and self.layout == 'sections':
            if sys.platform == 'darwin':
                self.click(self.find(image, labels, (divider, self.header_bottom, image.width, image.height)))
                return
            # The AI page description also mentions local models. Only the tabs below the mode picker are actionable.
            mode = self.find(image, ('traditional', '传统模式', '传统'),
                             (divider, self.header_bottom, image.width, min(360, image.height)))
            self.click(self.find(image, labels, (divider, round(mode[1]*image.height)+20, image.width, min(460, image.height))))
            return
        if labels == GUIDE:
            w, h = image.size
            for region in ((divider + 16, int(h * 0.45), w - 16, h - 16), (divider, self.header_bottom, w, h)):
                try:
                    self.click(self.find(image, labels, region))
                    return
                except RuntimeError:
                    crop = image.crop(region)
                    enlarged = crop.resize((crop.width * 2, crop.height * 2))
                    for psm in (11, 6):
                        words = ocr(enlarged, self.run.lang, psm)
                        point = locate(words, labels)
                        if point:
                            left, top, right, bottom = region
                            self.click(((left + point[0] * (right - left)) / w,
                                        (top + point[1] * (bottom - top)) / h))
                            return
            raise RuntimeError(f'Control not found: {labels[0]}')
        right = min(image.width, divider+153) if labels == SECTIONS['services'] else image.width
        bottom = self.header_bottom+74 if labels == SECTIONS['services'] else min(image.height, 370)
        point = self.find(image, labels, (divider, self.header_bottom, right, bottom))
        self.click(point)

    def guide(self):
        guide = self.snapshot('-guide')
        if prompt(ocr(guide, self.run.lang)) != 'welcome':
            raise RuntimeError('Reopened guide did not display welcome')
        self.run.check_window()
        self.desktop.key(False)
        time.sleep(0.55)
        self.destination(('overview', '概览'))

    def settings(self, name):
        image = self.snapshot('-before')
        if self.layout == 'inline':
            self.click(self.sidebar(image, ('settings', '设置')))
            image = self.destination(('settings', '设置'))
            link = {'models': MODELS, 'guide': GUIDE}.get(name, SECTIONS.get(name))
            self.settings_link(image, link, self.divider)
            if name == 'guide':
                self.guide()
            else:
                self.destination(('encryptedcloudsync', '加密云同步') if name == 'sync' else link)
            return

        # Section pages replace the main sidebar. Re-enter after each check
        # so a failed subpage cannot change the next step's starting state.
        self.run.check_window()
        self.desktop.key(True)
        time.sleep(0.45)
        image = self.snapshot('-rail')
        rail = (0, 0, 272, image.height)
        selected = {
            'models': 'advanced' if sys.platform == 'darwin' else 'services',
            'guide': 'about',
        }.get(name, name)
        self.click(self.find(image, SECTIONS[selected], rail))
        image = self.destination(SECTIONS[selected], 272)
        if name == 'guide':
            self.settings_link(image, GUIDE, 272)
            self.guide()
            return
        if name == 'models':
            self.settings_link(image, MODELS, 272)
            image = self.destination(MODELS, 272)
        self.click(self.find(image, BACK, (0, 0, 272, 130)))
        self.destination(('overview', '概览'))

    def group(self, group, child):
        image = self.snapshot('-before')
        try:
            self.sidebar(image, child)
        except RuntimeError:
            self.click(self.sidebar(image, group))
            image = self.snapshot('-expanded')
            self.sidebar(image, child)
        return image

    def style_page(self, child, heading=None):
        group = ('style', '风格')
        market = ('marketplace', '风格市场')
        image = self.group(group, market)
        if child == group:
            point = self.sidebar(image, ('polishmode', '润色模式'))
        else:
            point = self.sidebar(image, child)
        self.click(point)
        self.destination(heading or child)

    def assert_fixture_word(self, image, region):
        try:
            self.find(image, (self.word,), region)
            return
        except RuntimeError:
            pass
        crop = image.crop(region)
        blue = ImageOps.autocontrast(crop.convert('RGB').split()[2])
        gray = ImageOps.autocontrast(crop.convert('L'))
        enlarged_blue = blue.resize((blue.width * 2, blue.height * 2))
        enlarged_gray = gray.resize((gray.width * 2, gray.height * 2))
        expected = normalized(self.word)
        for candidate in (blue, gray, enlarged_blue, enlarged_gray, ImageOps.invert(enlarged_gray)):
            rgb = candidate.convert('RGB')
            for psm in (6, 11, 7):
                words = ocr(rgb, self.run.lang, psm)
                if expected in normalized(''.join(w for w, _, _ in words)):
                    return
        raise RuntimeError(f'Control not found: {self.word}')

    def add_word(self):
        image = self.page(('dictionary', '词典'))
        w, h = image.size
        self.click(self.filled_button(
            image,
            ('addword', '添加词条', 'newword', '新词'),
            (self.divider, 70, w, h),
        ))
        dialog = (max(0, w//2-300), max(0, h//2-290), min(w, w//2+300), min(h, h//2+300))
        self.find(self.snapshot('-dialog'), ('addnewwords', '添加新词'), dialog)
        self.run.check_window()
        self.desktop.type_word(self.word)
        time.sleep(0.35)
        typed = self.snapshot('-typed')
        for retry in range(2):
            try:
                self.assert_fixture_word(typed, dialog)
                break
            except RuntimeError:
                if retry == 1:
                    raise
                time.sleep(0.32)
                typed = self.snapshot('-typed-retry')
        footer = (dialog[0] + 180, dialog[3] - 120, dialog[2], dialog[3])
        try:
            save_btn = self.filled_button(typed, ('save', '保存'), footer)
        except RuntimeError:
            save_btn = self.filled_button(typed, ('save', '保存'), dialog)
        self.click(save_btn)
        self.snapshot('-submitted')
        self.page(('history', '历史'))
        saved = self.page(('dictionary', '词典'))
        self.assert_fixture_word(saved, (self.divider, 110, w, h))

    def ask_status(self):
        image = self.snapshot('-availability')
        self.find(image, ('comingsoon', '即将支持'),
                  (self.divider, 40, image.width, image.height))
        self.run.check_window()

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
                failed = self.snapshot('-failure')
                # Record the failed step first, then recover the main window for independent journeys.
                if matches(ocr(failed, self.run.lang), 'settings'):
                    for _ in range(3):
                        self.run.check_window()
                        self.desktop.key(False)
                        time.sleep(0.4)
                        if matches(ocr(self.snapshot('-recovery'), self.run.lang), 'home'):
                            break
                elif name == 'dictionary-add':
                    self.run.check_window()
                    self.desktop.key(False)
                    time.sleep(0.4)
            except Exception as capture_error:
                result['capture_error'] = str(capture_error)
        self.results.append(result)
        self.run.record('journey', result)
        print(self.name, result['status'], result.get('error', ''), flush=True)

    def execute(self):
        self.layout = self.run.report.get('settings_layout')
        if self.layout not in ('inline', 'sections'):
            self.results.append(dict(name='settings-layout', status='failed',
                                     error='Settings layout was not verified', screenshots=[]))
        for name in (('services', 'sync') if self.layout == 'inline' else SECTIONS):
            self.step(name, self.settings, name)
            if name == 'services':
                self.step('models', self.settings, 'models')
        self.step('history', self.page, ('history', '历史'))
        self.step('dictionary', self.page, ('dictionary', '词典'))
        self.step('dictionary-add', self.add_word)
        self.step('style-group', self.group, ('style', '风格'), ('marketplace', '风格市场'))
        self.step('styles', self.style_page, ('style', '风格'), ('outputstyle', '输出风格', 'stylepacks', '风格包'))
        self.step('automatic-styles', self.style_page, ('automaticstyles', '自动风格'))
        self.step('marketplace', self.style_page, ('marketplace', '风格市场'), ('stylepackmarketplace', '风格包市场'))
        self.step('tools-group', self.group, ('tools', '工具'), ('translation', '翻译'))
        self.step('ask', self.page, ('ask', '随便问'))
        self.step('ask-availability', self.ask_status)
        self.step('corrections', self.page, ('corrections', '纠正规则'), ('correctionrules', 'corrections', '纠正规则'))
        self.step('translation', self.page, ('translation', '翻译'))
        self.step('quick-notes', self.page, ('quicknotes', '速记'))
        self.step('usage', self.page, ('usage', '用量'))
        self.step('overview', self.page, ('overview', '概览'))
        self.step('guide', self.settings, 'guide')
        failed = [entry['name'] for entry in self.results if entry['status'] != 'passed']
        if failed:
            raise RuntimeError('Failed journeys: ' + ', '.join(failed))


class Run:
    def __init__(self, args, report):
        self.args = args
        self.report = report
        self.desktop = Desktop()
        if MAC and not shutil.which('tesseract'):
            self.lang = report['ocr'] = 'vision'
            self.chinese = False
            return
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
            if (sys.platform.startswith('linux') and owner is None and not activation_requested
                    and now()-self.tree.started > 3):
                visible = subprocess.run(
                    ['xdotool', 'search', '--onlyvisible', '--pid', str(self.tree.root.pid)],
                    capture_output=True, timeout=3, text=True,
                )
                for window_id in visible.stdout.splitlines():
                    name = command('xdotool', 'getwindowname', window_id)
                    if name.strip().lower() == 'openless':
                        self.record('activation', dict(pid=self.tree.root.pid, method='windowactivate'))
                        command('xdotool', 'windowactivate', window_id)
                        activation_requested = True
                        break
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
            if sys.platform.startswith('linux'):
                for diagnostic in (('xprop', '-root', '_NET_SUPPORTING_WM_CHECK', '_NET_ACTIVE_WINDOW'),
                                   ('xwininfo', '-root', '-tree')):
                    result = subprocess.run(diagnostic, text=True, capture_output=True, timeout=4)
                    self.record('x11', dict(command=diagnostic[0], output=result.stdout[:4096]))
            raise RuntimeError(f'No visible foreground application window, last observation {owner}, {box}')
        self.reach_home()
        if sys.platform.startswith('linux') and self.args.journeys and self.index == 1:
            reply = json.loads(command(str(self.args.bin), 'ctl', 'status', '--json'))
            if not reply.get('ok') or reply.get('headless') or not reply['presentation']['gui']:
                raise RuntimeError('Desktop control socket did not reach the active GUI')
            self.record('cli', 'active desktop status verified')
        if self.args.legacy_egui:
            self.legacy_destination(self.desktop.capture(self.box), False)
        self.sample('home')
        time.sleep(1)
        self.sample('idle')

    def legacy_target(self, image, opening):
        controls = WindowControls(self)
        if opening:
            region = (46, image.height-56, min(178, image.width), image.height-14)
            for psm in (7, 6, 11):
                point = locate(controls.read(image, region, psm), ('settings', '设置'))
                if point:
                    return point, 'click-bottom-left-settings'
            # The fixed egui footer has a single item in this region. Check the
            # dashboard heading and non-empty label area before using its center.
            controls.find(image, ('overview', '概览'), (198, 42, 710, 170))
            if ImageStat.Stat(image.crop(region).convert('L')).stddev[0] >= 4:
                return (82 / image.width, (image.height-36) / image.height), 'click-egui-footer'
            raise RuntimeError('Empty egui settings footer')
        try:
            return controls.find(image, BACK, (0, 35, 222, 145)), 'click-back-to-app'
        except RuntimeError:
            return None, 'escape-no-visible-back-label'

    def legacy_destination(self, image, opening):
        controls = WindowControls(self)
        # The egui rail is 214 px wide. A heading must also appear outside it.
        if opening:
            controls.find(image, SECTIONS['general'], (224, 36, 650, 175))
            rail = controls.read(image, (0, 35, 225, image.height), 6)
            if not locate(rail, BACK):
                controls.find(image, ('shortcuts', '快捷键'), (0, 35, 225, image.height))
        else:
            controls.find(image, ('overview', '概览'), (198, 42, 710, 170))
            self.legacy_target(image, True)

    def appearance_check(self, image):
        controls = WindowControls(self)
        width = 222 if self.args.legacy_egui else 272
        point = controls.find(image, SECTIONS['appearance'], (0, 0, width, image.height))
        self.record('input', dict(action='appearance', trigger='click-appearance', point=point))
        controls.press(point)
        time.sleep(0.45)
        after, _ = self.verify('appearance', 'appearance')
        if delta(image, after) < 0.005:
            raise RuntimeError('Mouse click did not change settings content')
        controls.find(after, SECTIONS['appearance'], (width, 0, min(after.width, width+550), 150))
        if self.args.legacy_egui:
            # egui remembers its selected category after CloseSettings.
            point = controls.find(after, SECTIONS['general'], (0, 35, width, after.height))
            controls.press(point)
            time.sleep(0.45)
            restored, _ = self.verify('legacy-general', 'settings')
            self.legacy_destination(restored, True)

    def interact(self, cycle, *, check_appearance=True):
        inline = False
        for opening, state in ((True, 'settings'), (False, 'home')):
            self.check_window()
            before = self.desktop.capture(self.box)
            self.sample('before_'+state)
            point = None
            trigger = ('cmd+comma' if MAC else 'ctrl+comma') if opening else 'escape'
            if self.args.legacy_egui:
                point, trigger = self.legacy_target(before, opening)
            self.record('input', dict(cycle=cycle, action=state, trigger=trigger, point=point))
            self.check_window()
            start = now()
            if point is not None:
                WindowControls(self).press(point)
            else:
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
                raise RuntimeError(f'No visible response to {trigger} for {state}')
            time.sleep(0.4)
            self.sample('transition_'+state)
            image, words = self.verify(f'{cycle:02}-{state}', state)
            if self.args.legacy_egui:
                self.legacy_destination(image, opening)
            self.report['interactions'].append(dict(cycle=cycle, action=state, trigger=trigger,
                                                    first_change_ms=1000*(observed-start)))
            self.record('interaction', self.report['interactions'][-1])
            if not check_appearance:
                continue
            if self.args.legacy_egui:
                if opening and cycle == 1:
                    self.appearance_check(image)
                continue
            if opening and cycle == 1:
                inline = inline_settings(words)
                self.report['settings_layout'] = 'inline' if inline else 'sections'
                self.record('settings_layout', self.report['settings_layout'])
                if inline:
                    continue
                self.appearance_check(image)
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

    def record_transitions(self):
        import imageio_ffmpeg

        self.check_window()
        frame = self.desktop.capture(self.box)
        width = frame.width - frame.width % 2
        height = frame.height - frame.height % 2
        fps = 60
        writer = imageio_ffmpeg.write_frames(
            str(self.args.out / 'settings.mp4'), (width, height), fps=fps,
            codec='libx264', quality=8, macro_block_size=1, output_params=['-preset', 'ultrafast'],
        )
        writer.send(None)
        timestamps = []
        try:
            for opening in (True, False):
                self.check_window()
                start = now()
                pressed = False
                previous = -1
                while now() - start < 1.2:
                    if not pressed and now() - start >= 0.2:
                        self.check_window()
                        self.desktop.key(opening)
                        pressed = True
                        self.record('recorded_input', dict(settings=opening, offset_ms=(now()-start)*1000))
                    captured = self.desktop.capture(self.box)
                    elapsed = now() - start
                    number = int(elapsed * fps)
                    if number > previous:
                        data = captured.crop((0, 0, width, height)).convert('RGB').tobytes()
                        for _ in range(previous+1, number):
                            writer.send(last if previous >= 0 else data)
                        writer.send(data)
                        last = data
                        previous = number
                        timestamps.append(dict(opening=opening, frame=number, ms=elapsed*1000))
                    time.sleep(max(0, (previous+1)/fps - (now()-start)))
                self.verify('recorded-settings' if opening else 'recorded-home', 'settings' if opening else 'home')
        finally:
            writer.close()
            (self.args.out / 'captured-frames.json').write_text(json.dumps(timestamps), encoding='utf8')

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
                    try:
                        for cycle in range(1, 31 if full else 2):
                            self.interact(cycle)
                    except RuntimeError as exc:
                        if not self.args.journeys:
                            raise
                        self.report['interaction_error'] = str(exc)
                        self.record('interaction_error', str(exc))
                    self.check_window()
                    self.sample('finished')
                    if self.args.journeys:
                        if not self.report.get('interaction_error'):
                            try:
                                self.record_transitions()
                            except Exception as exc:
                                self.report['recording_error'] = str(exc)
                        Journeys(self).execute()
                        if 'interaction_error' in self.report:
                            raise RuntimeError(self.report['interaction_error'])
                        if 'recording_error' in self.report:
                            raise RuntimeError(self.report['recording_error'])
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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--journeys', action='store_true', help='GPUI only: exercise UI in a fresh cloud profile')
    mode.add_argument('--legacy-egui', action='store_true', help='Linux 6b7871a75 only: click the egui Settings control')
    args = parser.parse_args()
    if args.legacy_egui and not sys.platform.startswith('linux'):
        parser.error('--legacy-egui is only supported on Linux')
    if not args.bin.is_absolute() or not args.bin.is_file() or not os.access(args.bin, os.X_OK):
        parser.error('--bin must be an absolute executable file')
    args.out.mkdir(parents=True, exist_ok=True)
    if any(args.out.iterdir()):
        parser.error('--out must be empty')
    report = dict(status='failed', suite=args.suite, platform=sys.platform, binary=str(args.bin),
                  startup='fresh process to first OCR-confirmed foreground screenshot; OS caches retained',
                  timing='recorded OS input to first >2.5% changed pixels, followed by OCR verification',
                  samples=[], window_ms=[], bounds=[], verified=[], interactions=[], metrics={}, journeys=[])
    if args.legacy_egui:
        report.update(settings_layout='legacy-egui', baseline='6b7871a75',
                      input_difference='Settings uses a pointer click instead of Ctrl+, on this Linux release')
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
