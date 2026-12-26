"""Exercise the shipped phone page in Chrome with synthetic data, without pairing."""
import base64
import html
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

SOURCE = Path("shared/assets/remote-input")
CASES = [("zh-CN", 320, 640), ("en", 390, 844), ("de", 360, 740)]
SAMPLE = """
<script>
window.addEventListener('load', async () => {
  await document.fonts.ready;
  const node = id => document.getElementById(id);
  const bounds = id => node(id).getBoundingClientRect();
  const overflow = () => document.documentElement.scrollWidth > innerWidth;
  const mode = parent.location.hash;
  // Save the natural entrance separately. Also sample both outcomes at the
  // actual end of their CSS animations, without changing the page stylesheet.
  const measured = mode === '#measure' || mode === '#reduced';
  const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (measured && reduced !== (mode === '#reduced')) {
    frameElement.dataset.metrics = 'wrong-motion-preference';
    return;
  }
  function settleIntro(id) {
    if (!measured && mode !== '#denied' && mode !== '#copied') return;
    for (const effect of node(id).getAnimations()) {
      if (['fadeIn', 'ol-opacity-in'].includes(effect.animationName)) effect.finish();
    }
  }
  function visibleResult() {
    return ['screen-rec', 'result-wrap', 'result-copy'].every(id => {
      const style = getComputedStyle(node(id));
      return style.opacity === '1' && style.visibility === 'visible' && bounds(id).height > 0;
    });
  }
  function layoutBox(element) {
    let x = 0, y = 0;
    for (let parent = element; parent; parent = parent.offsetParent) {
      x += parent.offsetLeft;
      y += parent.offsetTop;
    }
    return {x, y, width: element.offsetWidth, height: element.offsetHeight};
  }
  const changes = (initial, ...samples) => samples.flatMap(rect =>
    ['x', 'y', 'width', 'height'].map(key => Math.abs(initial[key] - rect[key])));
  const motion = () => ['screen-rec', 'result-wrap', 'result-copy']
    .map(id => getComputedStyle(node(id)).transform).join('/');
  settleIntro('screen-pin');
  const submit = node('btn-connect');
  const first = bounds('btn-connect');
  submit.click();
  const error = node('pin-error');
  if (error.hidden || !error.textContent || error.getAttribute('aria-hidden') !== 'false') return;
  const shift = Math.abs(first.y - bounds('btn-connect').y);
  const pinOverflow = overflow();
  if (parent.location.hash === '#pin') return;

  // Render a long result without any server, microphone access or stored credentials.
  node('screen-pin').classList.remove('active');
  node('screen-rec').classList.add('active');
  settleIntro('screen-rec');
  const idle = bounds('btn-record');
  node('result-text').textContent = 'src/notes/task_026.rs ' + 'word_'.repeat(100);
  node('result-wrap').hidden = false;
  const received = bounds('btn-record');
  const delta = Math.max(Math.abs(idle.x - received.x), Math.abs(idle.y - received.y));
  if (first.width < 44 || idle.width < 44 || !document.querySelector('.brand-logo-img').naturalWidth) return;
  const locale = document.documentElement.lang;
  const ready = {'zh-CN': '准备就绪', en: 'Ready', de: 'Bereit'};
  if (node('status-text').textContent !== ready[locale]) {
    frameElement.dataset.metrics = 'incorrect-ready-' + locale;
    return;
  }
  if (!measured && !['#denied', '#denied-intro', '#copied', '#copied-intro'].includes(mode)) return;

  // Simulate denied clipboard access, then success. The click goes through
  // the shipping event handler. Never touch the host clipboard or microphone.
  let allow = false;
  let copied;
  Object.defineProperty(navigator, 'clipboard', {value: {
    async writeText(text) {
      if (!allow) throw new Error('denied');
      copied = text;
    }
  }});
  document.execCommand = () => false;
  const button = node('result-copy');
  const beforeIntro = layoutBox(button);
  settleIntro('result-wrap');
  const original = button.getBoundingClientRect();
  const originalMotion = motion();
  const originalLayout = layoutBox(button);
  const delay = () => new Promise(resolve => setTimeout(resolve, 32));
  button.click();
  await delay();
  const denied = button.getBoundingClientRect();
  const deniedMotion = motion();
  const deniedLayout = layoutBox(button);
  const deniedOverflow = overflow();
  if (!button.classList.contains('copy-failed') || button.classList.contains('copied') ||
      copied !== undefined || document.querySelector('textarea')) {
    frameElement.dataset.metrics = 'incorrect-failure-' + locale;
    return;
  }
  if (measured && !visibleResult()) {
    frameElement.dataset.metrics = 'transparent-failure-' + locale;
    return;
  }
  if (mode === '#denied' || mode === '#denied-intro') return;
  allow = true;
  button.click();
  await delay();
  const confirmed = button.getBoundingClientRect();
  if (!button.classList.contains('copied') || button.classList.contains('copy-failed') ||
      copied !== node('result-text').textContent || original.height < 44) {
    frameElement.dataset.metrics = 'incorrect-retry-' + locale;
    return;
  }
  if (measured && !visibleResult()) {
    frameElement.dataset.metrics = 'transparent-retry-' + locale;
    return;
  }
  const visualShift = Math.max(...changes(original, denied, confirmed));
  const layoutShift = Math.max(...changes(beforeIntro, originalLayout, deniedLayout, layoutBox(button)));
  frameElement.dataset.geometry = [locale,
    'denied=' + changes(original, denied).join('/'),
    'confirmed=' + changes(original, confirmed).join('/'),
    'transform=' + [originalMotion, deniedMotion, motion()].join(';')].join(' ');
  frameElement.dataset.metrics = [locale, innerWidth, shift, delta, visualShift, layoutShift,
    Number(pinOverflow || deniedOverflow || overflow())].join(',');
});
</script>
"""


def sheet():
    template = (SOURCE / "index.html").read_text()
    template = template.replace('<link rel="stylesheet" href="/style.css" />',
                                "<style>" + (SOURCE / "style.css").read_text() + "</style>")
    for name in ["mic.png", "icon.png"]:
        data = base64.b64encode((SOURCE / name).read_bytes()).decode("ascii")
        template = template.replace(f'"/{name}"', f'"data:image/png;base64,{data}"')
    app = (SOURCE / "app.js").read_text()
    template = template.replace("<head>", """<head>
        <meta http-equiv="Content-Security-Policy" content="connect-src 'none'; img-src data:">
        <script>try { sessionStorage.setItem('ol_reloaded_once', '1'); } catch {}</script>""")
    template = template.replace('<script src="/app.js"></script>', f"<script>{app}</script>" + SAMPLE)
    frames = []
    for lang, width, height in CASES:
        doc = template.replace("%%OL_LANG%%", lang).replace("%%OL_DEFAULT_MODE%%", "toggle")
        frames.append(f'<iframe width="{width}" height="{height}" srcdoc="{html.escape(doc)}"></iframe>')
    return """<!doctype html><meta charset="utf-8"><style>
      body{display:flex;gap:12px;background:#777;margin:0}iframe{border:0;flex:none}
      </style>""" + "".join(frames)


def main():
    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    if not chrome or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("this layout check requires a disposable hosted Linux runner with Chrome")
    evidence = Path(os.environ["RUNNER_TEMP"])
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        page = root / "fixture.html"
        page.write_text(sheet())
        args = [chrome, "--headless", "--disable-background-networking", "--no-first-run",
                "--hide-scrollbars", "--window-size=1094,844",
                f"--user-data-dir={root / 'profile'}"]
        for key, fragment in [
            ("pair", "#pin"), ("record", ""),
            ("denied-intro", "#denied-intro"), ("copied-intro", "#copied-intro"),
            ("denied", "#denied"), ("copied", "#copied"),
        ]:
            target = evidence / f"native-web-{key}.png"
            subprocess.run([*args, "--virtual-time-budget=900", f"--screenshot={target}", page.as_uri() + fragment],
                           check=True, timeout=20, capture_output=True)
            assert target.stat().st_size > 1024
        for mode, flag in [("measure", "--force-prefers-no-reduced-motion"),
                           ("reduced", "--force-prefers-reduced-motion")]:
            result = subprocess.run(
                [*args, flag, "--virtual-time-budget=1800", "--dump-dom", page.as_uri() + "#" + mode],
                capture_output=True, text=True, timeout=20, check=True)
            check_layout(result.stdout, mode)


def check_layout(markup, mode):
    result_name = "reduced" if mode == "reduced" else "normal"
    values = re.findall(r'data-metrics="([^"]+)"', markup)
    details = re.findall(r'data-geometry="([^"]+)"', markup)
    for detail in details:
        print("Copy delta x/y/w/h", detail, result_name)
    assert len(values) == len(CASES), f"Unmeasured mobile views: {values}"
    failures = []
    for (lang, width, _), value in zip(CASES, values, strict=True):
        if value.count(",") != 6:
            failures.append(value)
            continue
        locale, actual, connect, record, copy, layout, overflow = value.split(",")
        print(f"Mobile layout {locale} {actual}px: validation shift {connect}px, "
              f"result shift {record}px, copy denial and retry shift {copy}px, "
              f"offset shift {layout}px, horizontal overflow {overflow} ({result_name})")
        if not (lang == locale and width == int(actual) and int(overflow) == 0 and
                all(0 <= float(shift) <= 0.5 for shift in (connect, record, copy, layout))):
            failures.append(value)
    assert not failures, f"Mobile layout failures: {failures}"
    assert len(details) == len(CASES), f"Missing copy geometry for {result_name} motion"
    print(f"PASS {result_name} motion: opaque copy failure and retry on {len(values)} mobile views")


if __name__ == "__main__":
    main()
