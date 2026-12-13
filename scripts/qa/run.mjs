#!/usr/bin/env node
/**
 * Unified cross-platform real-app autonomous E2E verification runner.
 *
 * Drives REAL compiled OpenLess binaries across Linux (openless-linux-web + Playwright Chromium,
 * plus optional Qt6 WebEngine CDP), Windows (real Tauri WebView2 CDP + qa-harness + native capsule),
 * and macOS (real Tauri WKWebView via /qa/webview/eval + screencapture + native capsule).
 *
 * Outputs a standardized Agent-readable evidence bundle:
 *   <out>/summary.json
 *   <out>/screenshots/*.png
 *   <out>/dumps/*.json
 *   <out>/logs/app.log
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import {
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import net from 'node:net';
import { QA_VOCAB_WORD, startMockCloudServer } from './mock-cloud-server.mjs';

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const APP_ROOT = join(REPO_ROOT, 'openless-all', 'app');

function parseArgs(argv) {
  const args = {
    platform: 'linux',
    suite: 'full',
    out: join(tmpdir(), `openless-qa-evidence-${Date.now()}`),
    bin: '',
    dist: join(APP_ROOT, 'dist'),
    capsuleBin: '',
    qtBin: '',
    keepData: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    const next = argv[i + 1];
    if (key === '--platform' && next) { args.platform = next; i += 1; }
    else if (key === '--suite' && next) { args.suite = next; i += 1; }
    else if (key === '--out' && next) { args.out = resolve(next); i += 1; }
    else if (key === '--bin' && next) { args.bin = resolve(next); i += 1; }
    else if (key === '--dist' && next) { args.dist = resolve(next); i += 1; }
    else if (key === '--capsule-bin' && next) { args.capsuleBin = resolve(next); i += 1; }
    else if (key === '--qt-bin' && next) { args.qtBin = resolve(next); i += 1; }
    else if (key === '--keep-data') { args.keepData = true; }
  }
  return args;
}

const sleep = (ms) => new Promise((resolvePromise) => setTimeout(resolvePromise, ms));

async function getFreePort() {
  return new Promise((resolvePort, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      const port = typeof addr === 'object' && addr ? addr.port : 0;
      srv.close(() => resolvePort(port));
    });
  });
}

async function loadPlaywright() {
  const pwEntry = join(APP_ROOT, 'node_modules', '@playwright', 'test', 'index.mjs');
  if (existsSync(pwEntry)) {
    return import(pathToFileURL(pwEntry).href);
  }
  const pwCore = join(APP_ROOT, 'node_modules', 'playwright', 'index.mjs');
  if (existsSync(pwCore)) {
    return import(pathToFileURL(pwCore).href);
  }
  return import('@playwright/test');
}

async function httpJson(url, { method = 'GET', headers = {}, body = undefined, timeoutMs = 20_000 } = {}) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const res = await fetch(url, {
      method,
      headers: {
        ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
        ...headers,
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: controller.signal,
    });
    const text = await res.text();
    let parsed = null;
    try {
      parsed = text ? JSON.parse(text) : null;
    } catch {
      parsed = { raw: text };
    }
    if (!res.ok) {
      throw new Error(`HTTP ${res.status} ${method} ${url}: ${text.slice(0, 300)}`);
    }
    return parsed;
  } finally {
    clearTimeout(timer);
  }
}

function sampleOsMemoryKiB(pid) {
  if (!pid) return null;
  try {
    if (process.platform === 'linux') {
      const status = readFileSync(`/proc/${pid}/status`, 'utf8');
      const m = status.match(/^VmRSS:\s+(\d+)\s+kB/m);
      return m ? Number(m[1]) : null;
    }
    if (process.platform === 'darwin') {
      const out = execFileSync('ps', ['-o', 'rss=', '-p', String(pid)], { encoding: 'utf8' }).trim();
      const n = Number(out);
      return Number.isFinite(n) && n > 0 ? n : null;
    }
    if (process.platform === 'win32') {
      const out = execFileSync(
        'pwsh',
        ['-NoProfile', '-Command', `(Get-Process -Id ${pid} -ErrorAction SilentlyContinue).WorkingSet64`],
        { encoding: 'utf8' },
      ).trim();
      const bytes = Number(out);
      return Number.isFinite(bytes) && bytes > 0 ? Math.round(bytes / 1024) : null;
    }
  } catch {
    return null;
  }
  return null;
}

class RealAppHarness {
  constructor(opts, dirs) {
    this.opts = opts;
    this.dirs = dirs;
    this.dataDir = mkdtempSync(join(tmpdir(), `openless-qa-data-${opts.platform}-`));
    this.logPath = join(dirs.logs, 'app.log');
    this.logStream = createWriteStream(this.logPath, { flags: 'a' });
    this.proc = null;
    this.port = 0;
    this.token = '';
    this.cdpPort = 0;
    this.browser = null;
    this.page = null;
    this.consoleErrors = [];
    this.pageErrors = [];
    this.rustPanics = [];
    this.peakRssKiB = 0;
    this.launchCount = 0;
  }

  log(line) {
    const stamped = `[${new Date().toISOString()}] ${line}\n`;
    this.logStream.write(stamped);
  }

  recordOutput(prefix, chunk) {
    const text = chunk.toString('utf8');
    for (const line of text.split(/\r?\n/)) {
      if (!line) continue;
      this.logStream.write(`[${prefix}] ${line.replace(/(OPENLESS_(?:QA_)?READY=\d+)\s+\S+/g, '$1 [redacted]')}\n`);
      if (/panicked at |fatal runtime error:|RUST_BACKTRACE|SIGSEGV|STATUS_ACCESS_VIOLATION/i.test(line)) {
        this.rustPanics.push(line);
      }
    }
  }

  async start() {
    this.launchCount += 1;
    const readyFile = join(this.dataDir, 'qa-ready.json');
    if (existsSync(readyFile)) rmSync(readyFile, { force: true });

    const env = {
      ...process.env,
      OPENLESS_QA_HARNESS: '1',
      OPENLESS_DATA_DIR: this.dataDir,
      OPENLESS_SHOW_MAIN_ON_START: '1',
      OPENLESS_NO_TRANSITION: '1',
      RUST_LOG: 'info',
    };
    const native = this.opts.suite === 'egui';
    if (native) {
      env.OPENLESS_DESKTOP_UI = 'egui';
      env.LANG = 'zh_CN.UTF-8';
      env.OPENLESS_QT_DESKTOP_CONTROL = '1';
      delete env.OPENLESS_NO_TRANSITION;
    } else {
      env.OPENLESS_DESKTOP_UI = 'web';
      if (this.opts.suite === 'desktop-comparison') {
        env.LANG = 'zh_CN.UTF-8';
        delete env.OPENLESS_NO_TRANSITION;
      }
    }

    if (this.opts.platform === 'linux') {
      env.OPENLESS_DIST = this.opts.dist;
      if (native) {
        env.OPENLESS_GUI_EXECUTABLE = join(REPO_ROOT, 'openless-all', 'linux', 'scripts', 'openless');
        env.XDG_CONFIG_HOME = join(this.dataDir, 'config');
      }
    } else if (this.opts.platform === 'windows' && !native) {
      this.cdpPort = await getFreePort();
      env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = `--remote-debugging-port=${this.cdpPort}`;
    }

    this.log(`launching ${this.opts.platform} binary=${this.opts.bin} dataDir=${this.dataDir} launch=#${this.launchCount}`);
    const proc = spawn(this.opts.bin, [], {
      env,
      stdio: [native ? 'pipe' : 'ignore', 'pipe', 'pipe'],
      windowsHide: false,
    });
    this.proc = proc;

    let readySettled = false;
    let stdoutBuffer = '';
    const readyFromStdout = new Promise((resolveReady, rejectReady) => {
      let buf = stdoutBuffer;
      const onExit = (code, signal) => {
        if (!readySettled) {
          rejectReady(new Error(`app exited prematurely before ready (code=${code}, signal=${signal})`));
        }
      };
      proc.once('exit', onExit);
      proc.stdout.on('data', (chunk) => {
        this.recordOutput('stdout', chunk);
        if (readySettled) return;
        buf += chunk.toString('utf8');
        const m = buf.match(/OPENLESS_(?:QA_)?READY=(\d+)\s+([0-9a-fA-F]+)/);
        if (m) {
          readySettled = true;
          proc.off('exit', onExit);
          resolveReady({ port: Number(m[1]), token: m[2] });
        }
      });
      proc.stderr.on('data', (chunk) => this.recordOutput('stderr', chunk));
    });

    const readinessRace = [readyFromStdout];
    if (this.opts.platform !== 'linux') {
      const readyFromFile = (async () => {
        const deadline = Date.now() + 45_000;
        while (!readySettled && Date.now() < deadline) {
          if (proc.exitCode !== null) {
            throw new Error(`app exited before qa-ready.json appeared (code=${proc.exitCode})`);
          }
          if (existsSync(readyFile)) {
            try {
              const parsed = JSON.parse(readFileSync(readyFile, 'utf8'));
              if (parsed.port && parsed.token) {
                readySettled = true;
                return { port: Number(parsed.port), token: String(parsed.token) };
              }
            } catch {
              // write in progress
            }
          }
          await sleep(150);
        }
        if (readySettled) return new Promise(() => {});
        throw new Error('timed out waiting for qa-ready.json');
      })();
      readyFromFile.catch(() => {});
      readinessRace.push(readyFromFile);
    }

    let timeoutHandle = null;
    const timeoutPromise = new Promise((_, rejectTimeout) => {
      timeoutHandle = setTimeout(() => rejectTimeout(new Error('timed out waiting for app readiness (45s)')), 45_000);
      timeoutHandle.unref();
    });

    const ready = await Promise.race([
      readinessRace.length === 1 ? readinessRace[0] : Promise.any(readinessRace),
      timeoutPromise,
    ]);
    readySettled = true;
    if (timeoutHandle) clearTimeout(timeoutHandle);
    this.port = ready.port;
    this.token = ready.token;
    this.log(`app ready on 127.0.0.1:${this.port} pid=${proc.pid}`);

    if (native) {
      if (this.opts.platform === 'linux') proc.stdin.write('OPENLESS_DESKTOP_SHOW\n');
    } else {
      await this.attachUi();
    }
    this.sampleRss();
  }

  async attachUi() {
    if (this.opts.platform === 'linux') {
      const pw = await loadPlaywright();
      this.browser = await pw.chromium.launch({ headless: true });
      const viewport = this.opts.suite === 'desktop-comparison'
        ? { width: 1024, height: 678 }
        : { width: 1280, height: 820 };
      const comparison = this.opts.suite === 'desktop-comparison';
      const context = await this.browser.newContext({
        viewport,
        ...(comparison ? { locale: 'zh-CN', colorScheme: 'dark' } : {}),
      });
      if (comparison) {
        await context.addInitScript(() => {
          localStorage.setItem('ol.locale', 'zh-CN');
          localStorage.setItem('ol-font-scale', 'large');
        });
      }
      await context.addInitScript((tok) => {
        window.__openlessToken = tok;
      }, this.token);
      this.page = await context.newPage();
      this.page.on('console', (msg) => {
        if (msg.type() === 'error') {
          this.consoleErrors.push(msg.text());
          this.log(`[browser.console.error] ${msg.text()}`);
        }
      });
      this.page.on('pageerror', (err) => {
        this.pageErrors.push(String(err));
        this.log(`[browser.pageerror] ${err}`);
      });
      await this.page.goto(`http://127.0.0.1:${this.port}/index.html?bridge=http`, {
        waitUntil: 'domcontentloaded',
        timeout: 30_000,
      });
      // Wait past the initial splash loader ("Starting OpenLess...") until real interactive UI mounts
      await this.page.waitForFunction(
        () => {
          const buttons = Array.from(document.querySelectorAll('button, [role="tab"], input')).filter((el) => {
            const r = el.getBoundingClientRect();
            return r.width > 12 && r.height > 12;
          });
          return buttons.length > 0;
        },
        null,
        { timeout: 25_000 },
      );
      return;
    }

    // macOS / Windows Tauri: wait for main webview to become responsive via /qa/webview/eval
    // and attach Playwright over CDP on Windows when available.
    const deadline = Date.now() + 30_000;
    let webviewReady = false;
    while (Date.now() < deadline) {
      try {
        await this.qaPost('/qa/show_window', { window: 'main' });
        const ready = await this.webviewEval(`
          if (!window.__openlessQaTrapInstalled) {
            window.__openlessQaTrapInstalled = true;
            window.__openlessQaConsoleErrors = [];
            window.__openlessQaPageErrors = [];
            const origErr = console.error.bind(console);
            console.error = (...a) => {
              window.__openlessQaConsoleErrors.push(a.map(x => String(x)).join(' '));
              return origErr(...a);
            };
            window.addEventListener('error', (e) => {
              window.__openlessQaPageErrors.push(String(e.message || e.error || e));
            });
            window.addEventListener('unhandledrejection', (e) => {
              window.__openlessQaPageErrors.push('UnhandledRejection: ' + String(e.reason || e));
            });
          }
          const visibleButtons = Array.from(document.querySelectorAll('button, [role="tab"], input')).filter((el) => {
            const r = el.getBoundingClientRect();
            return r.width > 12 && r.height > 12;
          }).length;
          return {
            hasTauri: Boolean(window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke),
            textLen: document.body ? document.body.innerText.trim().length : 0,
            visibleButtons,
            title: document.title || '',
          };
        `);
        if (ready?.hasTauri && ready?.visibleButtons > 0) {
          webviewReady = true;
          this.log(`tauri webview ready: title=${JSON.stringify(ready.title)} textLen=${ready.textLen} buttons=${ready.visibleButtons}`);
          break;
        }
      } catch (err) {
        this.log(`waiting for tauri webview: ${err.message}`);
      }
      await sleep(500);
    }
    if (!webviewReady) {
      throw new Error(`${this.opts.platform} Tauri main webview did not become ready within 30s`);
    }

    if (this.opts.platform === 'windows' && this.cdpPort > 0) {
      try {
        const pw = await loadPlaywright();
        this.browser = await pw.chromium.connectOverCDP(`http://127.0.0.1:${this.cdpPort}`, {
          timeout: 10_000,
        });
        const contexts = this.browser.contexts();
        const pages = contexts.flatMap((c) => c.pages());
        this.page = pages.find((p) => !p.url().includes('capsule') && !p.url().includes('ask')) || pages[0] || null;
        if (this.page) {
          this.log(`connected Playwright over WebView2 CDP: ${this.page.url()}`);
        }
      } catch (err) {
        this.log(`WebView2 CDP attach skipped (falling back to /qa/webview/eval): ${err.message}`);
      }
    }
  }

  sampleRss() {
    const rss = sampleOsMemoryKiB(this.proc?.pid);
    if (rss && rss > this.peakRssKiB) this.peakRssKiB = rss;
    return rss;
  }

  async qaGet(path) {
    const res = await httpJson(`http://127.0.0.1:${this.port}${path}`, {
      headers: { 'X-OpenLess-Token': this.token },
    });
    if (!res?.ok) throw new Error(`GET ${path} failed: ${JSON.stringify(res)}`);
    return res.value;
  }

  async qaPost(path, body = {}) {
    const res = await httpJson(`http://127.0.0.1:${this.port}${path}`, {
      method: 'POST',
      headers: { 'X-OpenLess-Token': this.token },
      body,
    });
    if (!res?.ok) throw new Error(`POST ${path} failed: ${JSON.stringify(res)}`);
    return res.value;
  }

  async webviewEval(script, windowName = 'main', timeoutMs = 20_000) {
    if (this.opts.platform === 'linux') {
      assert.ok(this.page, 'linux Playwright page not attached');
      return this.page.evaluate(async (src) => {
        const fn = new Function(`return (async () => {\n${src}\n})();`);
        return fn();
      }, script);
    }
    return this.qaPost('/qa/webview/eval', { window: windowName, script, timeoutMs });
  }

  async invoke(command, args = {}) {
    if (this.opts.platform === 'linux') {
      const res = await httpJson(`http://127.0.0.1:${this.port}/api/invoke`, {
        method: 'POST',
        headers: { 'X-OpenLess-Token': this.token },
        body: { id: `qa-${Date.now()}-${Math.random().toString(16).slice(2)}`, command, args },
      });
      if (!res?.ok) {
        const err = new Error(res?.error || `command ${command} failed`);
        err.code = res?.errorCode;
        throw err;
      }
      return res.value;
    }
    // Real Tauri IPC inside the live WKWebView / WebView2!
    const cmdJson = JSON.stringify(command);
    const argsJson = JSON.stringify(args ?? {});
    return this.webviewEval(
      `return await window.__TAURI_INTERNALS__.invoke(${cmdJson}, ${argsJson});`,
      'main',
      25_000,
    );
  }

  async drainWebviewErrors() {
    if (this.opts.platform === 'linux' || this.opts.suite === 'egui') return;
    try {
      const res = await this.webviewEval(`
        const c = (window.__openlessQaConsoleErrors || []).splice(0);
        const p = (window.__openlessQaPageErrors || []).splice(0);
        return { consoleErrors: c, pageErrors: p };
      `);
      for (const e of res?.consoleErrors || []) {
        this.consoleErrors.push(e);
        this.log(`[webview.console.error] ${e}`);
      }
      for (const e of res?.pageErrors || []) {
        this.pageErrors.push(e);
        this.log(`[webview.pageerror] ${e}`);
      }
    } catch {
      // ignore if shutting down
    }
  }

  async checkLayout(label) {
    const metrics = await this.webviewEval(`
      const doc = document.documentElement;
      const body = document.body;
      const overflowX = Math.max(0, (doc.scrollWidth || 0) - (window.innerWidth || 0));
      const buttons = Array.from(document.querySelectorAll('button, [role="tab"], nav a'))
        .filter((el) => {
          const r = el.getBoundingClientRect();
          return r.width > 0 && r.height > 0;
        })
        .slice(0, 20)
        .map((el) => (el.innerText || el.getAttribute('aria-label') || '').trim())
        .filter(Boolean);
      const chart = document.querySelector('.ol-overview-period-chart:not([data-dense])');
      let overviewChart = null;
      if (chart) {
        const bounds = (el) => el.getBoundingClientRect();
        const values = chart.querySelectorAll('.ol-overview-period-value');
        const bars = chart.querySelectorAll('.ol-overview-period-bar');
        const dates = chart.querySelectorAll('.ol-overview-period-dates > span');
        const summaryBottom = bounds(chart.previousElementSibling).bottom;
        overviewChart = {
          trackHeight: bounds(chart.querySelector('.ol-overview-period-track')).height,
          separated: Array.from(values).every((value, index) =>
            bounds(value).top >= summaryBottom &&
            bounds(value).bottom <= bounds(bars[index]).top + 1 &&
            bounds(bars[index]).bottom <= bounds(dates[index]).top,
          ),
        };
      }
      return {
        url: location.href,
        innerWidth: window.innerWidth,
        innerHeight: window.innerHeight,
        scrollWidth: doc.scrollWidth,
        scrollHeight: doc.scrollHeight,
        overflowX,
        textLength: body ? body.innerText.trim().length : 0,
        visibleControls: buttons,
        overviewChart,
      };
    `);
    writeFileSync(join(this.dirs.dumps, `layout-${label}.json`), JSON.stringify(metrics, null, 2));
    return metrics;
  }

  async screenshot(name) {
    const outPath = join(this.dirs.screenshots, `${name}.png`);
    if (this.page) {
      await this.page.screenshot({ path: outPath, fullPage: false });
      return outPath;
    }
    if (process.platform === 'darwin') {
      try {
        execFileSync('screencapture', ['-x', outPath], { timeout: 10_000 });
        if (existsSync(outPath)) return outPath;
      } catch (err) {
        this.log(`macOS screencapture failed (${name}): ${err.message}`);
      }
    } else if (process.platform === 'win32') {
      try {
        const ps = [
          'Add-Type -AssemblyName System.Drawing,System.Windows.Forms',
          '$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds',
          '$bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height)',
          '$g = [System.Drawing.Graphics]::FromImage($bmp)',
          'try { $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); $bmp.Save($env:OPENLESS_SHOT_PATH, [System.Drawing.Imaging.ImageFormat]::Png) } finally { $g.Dispose(); $bmp.Dispose() }',
        ].join('; ');
        execFileSync('pwsh', ['-NoProfile', '-Command', ps], {
          timeout: 15_000,
          env: { ...process.env, OPENLESS_SHOT_PATH: outPath },
          stdio: 'ignore',
        });
        if (existsSync(outPath)) return outPath;
      } catch (err) {
        this.log(`Windows screenshot failed (${name}): ${err.message}`);
      }
    }
    return null;
  }

  async stop({ hardKill = false } = {}) {
    await this.drainWebviewErrors();
    if (this.browser) {
      try {
        await this.browser.close();
      } catch {
        // ignore
      }
      this.browser = null;
      this.page = null;
    }
    if (!this.proc) return;
    const proc = this.proc;
    this.proc = null;

    if (proc.exitCode === null) {
      if (hardKill) {
        this.log(`hard-killing pid=${proc.pid} for WAL crash-recovery verification`);
        if (process.platform === 'win32') {
          try { execFileSync('taskkill', ['/PID', String(proc.pid), '/F', '/T'], { stdio: 'ignore' }); } catch {}
        } else {
          try { proc.kill('SIGKILL'); } catch {}
        }
      } else {
        try {
          await this.qaPost('/qa/shutdown', {});
        } catch {
          try { proc.kill('SIGTERM'); } catch {}
        }
      }
      await Promise.race([
        new Promise((resolveExit) => proc.once('exit', resolveExit)),
        sleep(8_000),
      ]);
      if (proc.exitCode === null) {
        if (process.platform === 'win32') {
          try { execFileSync('taskkill', ['/PID', String(proc.pid), '/F', '/T'], { stdio: 'ignore' }); } catch {}
        } else {
          try { proc.kill('SIGKILL'); } catch {}
        }
      }
    }
  }

  async restart({ hardKill = false } = {}) {
    await this.stop({ hardKill });
    await sleep(400);
    await this.start();
  }

  cleanup() {
    try { this.logStream.end(); } catch {}
    if (!this.opts.keepData) {
      try { rmSync(this.dataDir, { recursive: true, force: true }); } catch {}
    }
  }
}

async function runNativeCapsuleProbe(capsuleBin, outDir, app) {
  const proc = spawn(capsuleBin, [], { stdio: ['pipe', 'pipe', 'pipe'] });
  const lines = [];
  let stderr = '';
  let buf = '';
  const waitLine = (predicate, timeoutMs = 15_000) =>
    new Promise((resolveLine, rejectLine) => {
      const existing = lines.find(predicate);
      if (existing) return resolveLine(existing);
      const timer = setTimeout(() => rejectLine(new Error('capsule timed out waiting for stdout message')), timeoutMs);
      const onData = (chunk) => {
        buf += chunk.toString('utf8');
        while (buf.includes('\n')) {
          const idx = buf.indexOf('\n');
          const raw = buf.slice(0, idx).trim();
          buf = buf.slice(idx + 1);
          if (!raw) continue;
          try {
            const msg = JSON.parse(raw);
            lines.push(msg);
            if (predicate(msg)) {
              clearTimeout(timer);
              proc.stdout.off('data', onData);
              resolveLine(msg);
            }
          } catch {
            // ignore non-json
          }
        }
      };
      proc.stdout.on('data', onData);
      proc.once('exit', (code) => {
        clearTimeout(timer);
        rejectLine(new Error(`capsule exited early with code ${code}: ${stderr.slice(0, 300)}`));
      });
    });

  proc.stderr.on('data', (c) => { stderr += c.toString('utf8'); });

  try {
    let ready;
    try {
      ready = await waitLine((m) => m.type === 'ready');
    } catch (err) {
      // GitHub Windows CI VMs ship Microsoft GDI Generic OpenGL 1.1 only; verify clean
      // non-panic exit and confirm the live desktop app fell back to the WebView capsule.
      if (process.platform === 'win32' && /requires opengl 2\.0\+/i.test(String(err.message || err))) {
        assert.ok(!/panicked at |STATUS_ACCESS_VIOLATION/i.test(stderr), `native capsule panicked on OpenGL 1.1: ${stderr}`);
        const st = await app.qaGet('/qa/state');
        const hasFallbackCapsule = (st?.extra?.windows || []).some((w) => w.label === 'capsule');
        assert.ok(hasFallbackCapsule, 'Windows Tauri host must retain WebView capsule fallback when OpenGL 2.0+ is unavailable');
        const result = {
          protocolVersion: 2,
          softwareGlUnavailable: true,
          cleanExitCode: proc.exitCode,
          webviewFallbackPresent: hasFallbackCapsule,
          note: 'Runner VM provides Microsoft GDI Generic OpenGL 1.1 only; verified non-panic capsule exit + live WebView capsule fallback.',
        };
        writeFileSync(join(outDir, 'dumps', 'native-capsule.json'), JSON.stringify(result, null, 2));
        return result;
      }
      throw err;
    }
    assert.equal(ready.version, 2, `capsule must speak protocol v2 (got ${JSON.stringify(ready)})`);

    let seq = 1;
    const sendFrame = ({ phase, theme, audioLevel, transcript }) => {
      const msg = {
        type: 'frame',
        version: 2,
        frame: {
          session_id: 'qa-native-capsule-probe',
          sequence: seq++,
          interactive: true,
          theme,
          state: {
            phase,
            text: '',
            audio_level: audioLevel,
            translation_active: false,
            style: 'classic',
          },
          transcript,
          show_transcript: true,
          transcript_font_size: 14,
          bounds: [200, 420, 460, 158],
        },
      };
      proc.stdin.write(`${JSON.stringify(msg)}\n`);
    };

    sendFrame({ phase: 'recording', theme: 'dark', audioLevel: 0.65, transcript: 'OpenLess native capsule live verification' });
    await sleep(300);
    const rssKiB = sampleOsMemoryKiB(proc.pid);
    sendFrame({ phase: 'polishing', theme: 'light', audioLevel: 0.1, transcript: 'Polishing transcript...' });
    await sleep(250);
    sendFrame({ phase: 'completed', theme: 'light', audioLevel: 0, transcript: 'Verified.' });
    await sleep(200);
    proc.stdin.write(`${JSON.stringify({ type: 'shutdown', version: 2 })}\n`);
    proc.stdin.end();
    const exitCode = await Promise.race([
      new Promise((resolveExit) => proc.once('exit', (code) => resolveExit(code))),
      sleep(8_000).then(() => 'timeout'),
    ]);
    assert.equal(exitCode, 0, `capsule did not exit cleanly (got ${exitCode})`);
    writeFileSync(join(outDir, 'dumps', 'native-capsule.json'), JSON.stringify({ ready, rssKiB, exitCode }, null, 2));
    return { protocolVersion: ready.version, rssKiB, exitCode };
  } finally {
    if (proc.exitCode === null) {
      try { proc.kill('SIGKILL'); } catch {}
    }
  }
}

async function runLinuxQtProbe(qtBin, hostBin, distDir, outDir) {
  const cdpPort = await getFreePort();
  const dataDir = mkdtempSync(join(tmpdir(), 'openless-qa-qt-'));
  const proc = spawn(qtBin, [], {
    env: {
      ...process.env,
      OPENLESS_QA_HARNESS: '1',
      OPENLESS_DATA_DIR: dataDir,
      OPENLESS_DIST: distDir,
      OPENLESS_HOST_BIN: hostBin,
      OPENLESS_QT_SHOW_MAIN: '1',
      QTWEBENGINE_REMOTE_DEBUGGING: String(cdpPort),
      QTWEBENGINE_CHROMIUM_FLAGS: '--no-sandbox --disable-gpu',
      QT_QPA_PLATFORM: process.env.QT_QPA_PLATFORM || 'xcb',
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  let logs = '';
  proc.stdout.on('data', (c) => { logs += c.toString('utf8'); });
  proc.stderr.on('data', (c) => { logs += c.toString('utf8'); });

  let browser = null;
  try {
    const pw = await loadPlaywright();
    const deadline = Date.now() + 30_000;
    while (Date.now() < deadline) {
      if (proc.exitCode !== null) {
        throw new Error(`openless-qt exited early (${proc.exitCode}): ${logs.slice(-600)}`);
      }
      try {
        browser = await pw.chromium.connectOverCDP(`http://127.0.0.1:${cdpPort}`, { timeout: 3_000 });
        break;
      } catch {
        await sleep(400);
      }
    }
    assert.ok(browser, `failed to attach Playwright CDP to openless-qt on port ${cdpPort}`);
    const page = browser.contexts().flatMap((c) => c.pages())[0];
    assert.ok(page, 'openless-qt opened zero WebEngine pages');
    await page.waitForFunction(() => document.body && document.body.innerText.trim().length > 0, null, { timeout: 20_000 });
    const shot = join(outDir, 'screenshots', 'linux-qt-main.png');
    await page.screenshot({ path: shot });
    const info = await page.evaluate(() => ({
      url: location.href,
      width: window.innerWidth,
      height: window.innerHeight,
      overflowX: Math.max(0, document.documentElement.scrollWidth - window.innerWidth),
      textLen: document.body.innerText.trim().length,
    }));
    writeFileSync(join(outDir, 'dumps', 'linux-qt.json'), JSON.stringify(info, null, 2));
    return info;
  } finally {
    if (browser) { try { await browser.close(); } catch {} }
    if (proc.exitCode === null) { try { proc.kill('SIGTERM'); } catch {} }
    await sleep(500);
    if (proc.exitCode === null) { try { proc.kill('SIGKILL'); } catch {} }
    writeFileSync(join(outDir, 'logs', 'linux-qt.log'), logs);
    try { rmSync(dataDir, { recursive: true, force: true }); } catch {}
  }
}

async function configureLoopbackDictation(app, mock) {
  // Configure real OpenAI-compatible ASR & custom LLM pointing to loopback mock server
  const asrChannel = await app.invoke('create_channel', {
    kind: 'asr',
    providerType: 'openai-compatible',
    name: 'QA Loopback ASR',
  });
  const asrId = typeof asrChannel === 'string' ? asrChannel : (asrChannel?.id || asrChannel?.channel?.id);
  assert.ok(asrId, `create_channel(asr) must return channel id (got ${JSON.stringify(asrChannel)})`);

  await app.invoke('set_credential', { account: 'asr.api_key', value: 'qa-asr-secret-token', provider: asrId });
  await app.invoke('set_credential', { account: 'asr.endpoint', value: mock.baseUrl, provider: asrId });
  await app.invoke('set_credential', { account: 'asr.model', value: 'qa-asr-model', provider: asrId });
  await app.invoke('set_active_asr_provider', { provider: asrId });

  const llmChannel = await app.invoke('create_channel', {
    kind: 'llm',
    providerType: 'custom',
    name: 'QA Loopback LLM',
  });
  const llmId = typeof llmChannel === 'string' ? llmChannel : (llmChannel?.id || llmChannel?.channel?.id);
  assert.ok(llmId, `create_channel(llm) must return channel id (got ${JSON.stringify(llmChannel)})`);

  await app.invoke('set_credential', { account: 'ark.api_key', value: 'qa-llm-secret-token', provider: llmId });
  await app.invoke('set_credential', { account: 'ark.endpoint', value: mock.v1Url, provider: llmId });
  await app.invoke('set_credential', { account: 'ark.model_id', value: 'qa-llm-model', provider: llmId });
  await app.invoke('set_active_llm_provider', { provider: llmId });

  // Ensure traditional pipeline + active light polish mode
  await app.invoke('update_setting_fields', {
    edits: { '/pipelineMode': 'traditional', '/multimodalPipelineEnabled': false },
  });
}

async function waitForDictationIdle(app, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const st = await app.qaGet('/qa/state');
    const phase = st?.snapshot?.dictation?.phase;
    const pendingJobs = Array.isArray(st?.snapshot?.processingDictations)
      ? st.snapshot.processingDictations.length
      : 0;
    if ((phase === 'idle' || phase === 'Idle') && pendingJobs === 0 && st?.voiceRuntimeIdle !== false) {
      return st;
    }
    await sleep(120);
  }
  const last = await app.qaGet('/qa/state');
  throw new Error(
    `dictation did not drain to idle within ${timeoutMs}ms (phase=${JSON.stringify(last?.snapshot?.dictation?.phase)}, processing=${last?.snapshot?.processingDictations?.length ?? 0})`,
  );
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  assert.ok(opts.bin && existsSync(opts.bin), `missing app binary: ${opts.bin}`);

  const dirs = {
    root: opts.out,
    screenshots: join(opts.out, 'screenshots'),
    dumps: join(opts.out, 'dumps'),
    logs: join(opts.out, 'logs'),
  };
  for (const d of Object.values(dirs)) mkdirSync(d, { recursive: true });

  if (opts.suite === 'egui') {
    const { runDesktop } = await import('./desktop.mjs');
    const mock = await startMockCloudServer();
    try {
      return await runDesktop(new RealAppHarness(opts, dirs), runNativeCapsuleProbe, {
        mock, configureLoopbackDictation, waitForDictationIdle,
      });
    } finally {
      await mock.close();
    }
  }

  const mock = await startMockCloudServer();
  const app = new RealAppHarness(opts, dirs);
  const summary = {
    platform: opts.platform,
    suite: opts.suite,
    startedAt: new Date().toISOString(),
    finishedAt: null,
    passed: false,
    journeys: [],
    metrics: {},
    errors: { consoleErrors: [], pageErrors: [], rustPanics: [] },
    mockRequests: {},
  };

  async function runJourney(name, fn) {
    const t0 = Date.now();
    app.log(`=== JOURNEY START: ${name} ===`);
    try {
      const details = await fn();
      const durationMs = Date.now() - t0;
      summary.journeys.push({ name, passed: true, durationMs, details: details ?? {} });
      app.log(`=== JOURNEY PASS: ${name} (${durationMs}ms) ===`);
    } catch (err) {
      const durationMs = Date.now() - t0;
      const message = String(err?.stack || err);
      summary.journeys.push({ name, passed: false, durationMs, error: message });
      app.log(`=== JOURNEY FAIL: ${name} (${durationMs}ms): ${message} ===`);
      try { await app.screenshot(`FAIL-${name}`); } catch {}
    }
  }

  try {
    await app.start();
    const initialRssKiB = app.sampleRss();

    // 1. Cold start, startup contract & onboarding persistence across restart
    await runJourney('01-cold-start-and-onboarding', async () => {
      const snap = await app.invoke('get_startup_snapshot', {});
      assert.equal(snap.contractVersion, '2.0.0', 'contractVersion must be 2.0.0');
      assert.equal(snap.backend?.running, true, 'backend must report running=true');

      const layout = await app.checkLayout('cold-start');
      assert.ok(layout.textLength > 10, `rendered UI body should not be empty (got ${layout.textLength})`);
      await app.screenshot('01-cold-start');

      const obBefore = await app.invoke('get_desktop_onboarding_state', {});
      await app.invoke('set_desktop_onboarding_finished', { finished: true });
      await app.restart({ hardKill: false });

      const obAfter = await app.invoke('get_desktop_onboarding_state', {});
      assert.equal(obAfter?.finished, true, 'onboarding finished flag must persist across restart');
      await app.screenshot('01-post-onboarding');
      return { beforeFinished: obBefore?.finished ?? null, afterFinished: obAfter?.finished, layoutOverflowX: layout.overflowX };
    });

    // 2. Settings CAS concurrent patches + restart durability
    await runJourney('02-settings-cas-and-restart', async () => {
      const before = await app.invoke('get_settings', {});
      assert.ok(before && typeof before === 'object', 'get_settings must return preferences object');

      // Rapid sequential & concurrent field patches verifying Core CAS serialization
      await app.invoke('update_setting_fields', {
        edits: {
          '/themeMode': 'dark',
          '/recordAudioForDebug': true,
        },
      });
      await Promise.all([
        app.invoke('update_setting_fields', { edits: { '/historyRetentionDays': 14 } }),
        app.invoke('update_setting_fields', { edits: { '/restoreClipboardAfterPaste': false } }),
      ]);

      await app.restart({ hardKill: false });
      const after = await app.invoke('get_settings', {});
      assert.equal(after.themeMode, 'dark', 'themeMode must survive restart');
      assert.equal(after.recordAudioForDebug, true, 'recordAudioForDebug must survive restart');
      assert.equal(after.historyRetentionDays, 14, 'historyRetentionDays must survive restart');
      assert.equal(after.restoreClipboardAfterPaste, false, 'restoreClipboardAfterPaste must survive restart');
      return {
        themeMode: after.themeMode,
        recordAudioForDebug: after.recordAudioForDebug,
        historyRetentionDays: after.historyRetentionDays,
        restoreClipboardAfterPaste: after.restoreClipboardAfterPaste,
      };
    });

    // 3. Credentials (sandboxed vault), Vocabulary, 3x Continuous Dictations, and Hard-Kill WAL Recovery
    await runJourney('03-dictation-continuous-and-wal-recovery', async () => {
      await configureLoopbackDictation(app, mock);

      // Add custom vocabulary word to verify real prompt compilation carries it to LLM
      const vocabWord = QA_VOCAB_WORD;
      await app.invoke('add_vocab', { phrase: vocabWord, note: 'qa-e2e-marker' });

      // Run 3 rapid back-to-back dictation sessions
      const turns = [
        'first continuous dictation turn alpha',
        'second continuous dictation turn beta',
        'third continuous dictation turn gamma',
      ];
      mock.setControl({ asrQueue: [...turns] });

      for (let i = 0; i < turns.length; i += 1) {
        await app.qaPost('/qa/inject/audio', { label: `turn-${i + 1}`, durationMs: 900 });
        await app.invoke('start_dictation', {});
        await sleep(120);
        await app.invoke('stop_dictation', {});
        await waitForDictationIdle(app, 20_000);
      }

      const preCrashState = await app.qaGet('/qa/state');
      writeFileSync(join(dirs.dumps, 'pre-crash-state.json'), JSON.stringify(preCrashState, null, 2));

      const mockReqs = mock.getState().requests;
      const asrReqs = mockReqs.filter((r) => r.kind === 'asr');
      const llmReqs = mockReqs.filter((r) => r.kind === 'llm');
      assert.ok(asrReqs.length >= 3, `expected >=3 real ASR HTTP calls, got ${asrReqs.length}`);
      assert.ok(asrReqs.every((r) => r.wav.hasRiffWave && r.wav.totalBytes > 500), 'every ASR request must carry real RIFF/WAVE audio');
      assert.ok(llmReqs.length >= 3, `expected >=3 real LLM HTTP calls, got ${llmReqs.length}`);
      assert.ok(
        llmReqs.some((r) => r.hasVocabMarker),
        `real prompt compilation must propagate vocabulary term ${vocabWord}`,
      );
      assert.ok(preCrashState.historyCount >= 3, `expected >=3 persisted history entries, got ${preCrashState.historyCount}`);
      assert.ok(
        (preCrashState.insertions || []).filter((e) => e.event === 'finish' && e.outcome === 'Inserted').length >= 3,
        'all 3 dictated segments must reach TextInserter::finish(Inserted)',
      );

      const beforeKill = await app.invoke('list_history', {});
      assert.ok(Array.isArray(beforeKill) && beforeKill.length >= 3);
      const { sqliteBytes, sqliteWalBytes } = preCrashState.storage;
      assert.ok(Number.isSafeInteger(sqliteBytes) && sqliteBytes > 0, 'expected a SQLite database');
      assert.ok(Number.isSafeInteger(sqliteWalBytes) && sqliteWalBytes >= 0, 'missing SQLite WAL metric');
      await app.restart({ hardKill: true });

      const recoveredHistory = await app.invoke('list_history', {});
      assert.deepEqual(recoveredHistory, beforeKill, 'SQLite recovery must preserve every history entry in order');
      const recoveredVocab = await app.invoke('list_vocab', {});
      assert.ok(
        Array.isArray(recoveredVocab) && recoveredVocab.some((v) => v.phrase === vocabWord),
        'vocabulary entry must survive crash restart',
      );
      const recoveredState = await app.qaGet('/qa/state');
      writeFileSync(join(dirs.dumps, 'post-crash-recovery-state.json'), JSON.stringify(recoveredState, null, 2));
      return {
        asrCalls: asrReqs.length,
        llmCalls: llmReqs.length,
        recoveredHistoryCount: recoveredHistory.length,
        sqliteBytesBeforeCrash: sqliteBytes,
        sqliteWalBytesBeforeCrash: sqliteWalBytes,
      };
    });

    // 4. Real UI navigation, layout integrity & visual screenshots
    if (opts.suite !== 'smoke') {
      await runJourney('04-ui-navigation-and-layout', async () => {
        const dismissNavigationPrompts = () => app.webviewEval(`
          const visibleDialogs = () => Array.from(document.querySelectorAll('[role="dialog"], [role="alertdialog"]'))
            .filter((dialog) => dialog.getClientRects().length > 0);
          for (let attempt = 0; attempt < 5; attempt++) {
            const dialogs = visibleDialogs();
            if (dialogs.length === 0) return [];
            const dismiss = dialogs.flatMap((dialog) => Array.from(dialog.querySelectorAll('button')))
              .find((button) => /not now|later|skip|dismiss|稍后|暂不/i.test(button.textContent || ''));
            if (!dismiss) break;
            dismiss.click();
            await new Promise((resolve) => setTimeout(resolve, 250));
          }
          return visibleDialogs().map((dialog) => dialog.getAttribute('aria-labelledby') || dialog.textContent.slice(0, 80));
        `);
        const assertUnobstructed = async () => {
          const dialogs = await dismissNavigationPrompts();
          assert.deepEqual(dialogs, [], 'navigation must be visible without a modal covering it');
        };
        await assertUnobstructed();

        const navResults = [];
        const navSelectors = await app.webviewEval(`
          const items = Array.from(document.querySelectorAll('nav button, [role="tablist"] button, aside button'))
            .filter((el) => {
              const r = el.getBoundingClientRect();
              return r.width > 10 && r.height > 10;
            })
            .slice(0, 6);
          return items.map((el, idx) => ({
            index: idx,
            label: (el.innerText || el.getAttribute('aria-label') || ('nav-' + idx)).trim().slice(0, 40),
          }));
        `);

        for (const item of navSelectors || []) {
          await app.webviewEval(`
            const items = Array.from(document.querySelectorAll('nav button, [role="tablist"] button, aside button'))
              .filter((el) => { const r = el.getBoundingClientRect(); return r.width > 10 && r.height > 10; });
            if (items[${item.index}]) items[${item.index}].click();
          `);
          await sleep(300);
          await assertUnobstructed();
          const layout = await app.checkLayout(`nav-${item.index}`);
          await app.screenshot(`04-nav-${item.index}`);
          navResults.push({ ...item, overflowX: layout.overflowX, textLength: layout.textLength });
          assert.ok(layout.overflowX <= 4, `horizontal layout overflow (${layout.overflowX}px) on nav[${item.index}] (${item.label})`);
          if (layout.overviewChart) {
            assert.ok(layout.overviewChart.separated, 'Overview values, bars and dates must not overlap');
            assert.ok(layout.overviewChart.trackHeight >= 24, 'Overview must leave room for visible bars');
          }
        }
        assert.ok(navResults.length > 0, 'navigation journey must find and exercise visible navigation controls');
        return { visited: navResults.length, navResults };
      });

      // 5. Abnormal & fault-injection paths + clean recovery
      await runJourney('05-faults-and-error-recovery', async () => {
        // (a) Microphone permission denied
        await app.qaPost('/qa/inject/fault', { micDenied: true });
        let micDeniedErr = null;
        try {
          await app.invoke('start_dictation', {});
        } catch (err) {
          micDeniedErr = String(err.message || err);
        }
        assert.ok(micDeniedErr, 'micDenied fault must reject start_dictation cleanly');
        await waitForDictationIdle(app, 10_000);

        // (b) ASR HTTP 500 server failure -> must not wedge dictation state machine
        await app.qaPost('/qa/inject/fault', {});
        mock.setControl({ asrFault: { status: 500 } });
        await app.qaPost('/qa/inject/audio', { label: 'fault-asr-500', durationMs: 800 });
        await app.invoke('start_dictation', {});
        await sleep(100);
        try {
          await app.invoke('stop_dictation', {});
        } catch {
          // expected failure or async error event
        }
        await waitForDictationIdle(app, 15_000);

        // (c) Copy-fallback outcome on insertion
        mock.setControl({ asrFault: null, asrQueue: ['clipboard fallback verification'] });
        await app.qaPost('/qa/inject/fault', { copyFallback: true });
        await app.qaPost('/qa/inject/audio', { label: 'copy-fallback', durationMs: 800 });
        await app.invoke('start_dictation', {});
        await sleep(100);
        await app.invoke('stop_dictation', {});
        await waitForDictationIdle(app, 15_000);

        const afterFallback = await app.qaGet('/qa/state');
        assert.ok(
          (afterFallback.insertions || []).some((e) => e.outcome === 'CopiedFallback'),
          'copyFallback fault must produce CopiedFallback insertion outcome',
        );

        // (d) Immediate clean recovery back to normal Inserted dictation
        await app.qaPost('/qa/inject/fault', {});
        mock.setControl({ asrFault: null, llmFault: null, asrQueue: ['post fault recovery success'] });
        await app.qaPost('/qa/inject/audio', { label: 'recovery-ok', durationMs: 800 });
        await app.invoke('start_dictation', {});
        await sleep(100);
        await app.invoke('stop_dictation', {});
        await waitForDictationIdle(app, 15_000);
        const afterRecovery = await app.qaGet('/qa/state');
        assert.equal(afterRecovery.insertions?.at(-1)?.outcome, 'Inserted', 'must recover cleanly to Inserted after faults');
        return { micDeniedErr, recovered: true };
      });

      // 6. Native Capsule sidecar v2 verification (macOS / Windows)
      if (opts.capsuleBin && existsSync(opts.capsuleBin)) {
        await runJourney('06-native-capsule-sidecar', async () => {
          return runNativeCapsuleProbe(opts.capsuleBin, dirs.root, app);
        });
      }

      // 6b. Linux Qt6 WebEngine native shell verification under Xvfb
      if (opts.platform === 'linux' && opts.qtBin && existsSync(opts.qtBin)) {
        await runJourney('06-linux-qt-native-shell', async () => {
          return runLinuxQtProbe(opts.qtBin, opts.bin, opts.dist, dirs.root);
        });
      }

      // 7. Continuous soak & resource footprint gate
      await runJourney('07-soak-and-resource-metrics', async () => {
        const cycles = opts.suite === 'soak' ? 12 : 4;
        const startRss = app.sampleRss();
        for (let i = 0; i < cycles; i += 1) {
          mock.setControl({ asrQueue: [`soak dictation cycle ${i + 1}`] });
          await app.qaPost('/qa/inject/audio', { label: `soak-${i + 1}`, durationMs: 600 });
          await app.invoke('start_dictation', {});
          await sleep(60);
          await app.invoke('stop_dictation', {});
          await waitForDictationIdle(app, 15_000);
          app.sampleRss();
        }
        await sleep(1_500);
        const endRss = app.sampleRss();
        const finalState = await app.qaGet('/qa/state');
        writeFileSync(join(dirs.dumps, 'final-state.json'), JSON.stringify(finalState, null, 2));
        // Dismiss any update/promo dialog or copy-fallback toast, then navigate to History
        // so 07-final-state.png visibly verifies rendered dictated entries without overlays.
        await app.webviewEval(`
          for (let attempt = 0; attempt < 4; attempt++) {
            const dialog = document.querySelector('[role="dialog"], [role="alertdialog"]');
            if (!dialog) break;
            const btns = Array.from(dialog.querySelectorAll('button'));
            const dismiss = btns.find((b) => /not now|later|skip|dismiss|close|稍后|暂不|关闭/i.test((b.innerText || b.getAttribute('aria-label') || '').trim())) || btns[0];
            if (dismiss) dismiss.click();
            else document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
          }
          const dismissToast = Array.from(document.querySelectorAll('button'))
            .filter((b) => /^(dismiss|close|关闭)$/i.test((b.innerText || b.getAttribute('aria-label') || '').trim()));
          for (const b of dismissToast) b.click();
          const hist = Array.from(document.querySelectorAll('nav button, aside button'))
            .find((b) => /history|历史/i.test(b.innerText || b.getAttribute('aria-label') || ''));
          if (hist) hist.click();
          return Boolean(hist);
        `);
        await sleep(350);
        await app.screenshot('07-final-state');
        return {
          cycles,
          initialRssKiB,
          startRssKiB: startRss,
          endRssKiB: endRss,
          peakRssKiB: app.peakRssKiB,
          rssDeltaKiB: startRss && endRss ? endRss - startRss : null,
          finalHistoryCount: finalState.historyCount,
        };
      });
    }

    await app.drainWebviewErrors();
    summary.errors.consoleErrors = app.consoleErrors;
    summary.errors.pageErrors = app.pageErrors;
    summary.errors.rustPanics = app.rustPanics;
    summary.metrics = {
      initialRssKiB,
      peakRssKiB: app.peakRssKiB,
      launchCount: app.launchCount,
    };
    summary.mockRequests = {
      asrCount: mock.getState().asrCount,
      llmCount: mock.getState().llmCount,
      total: mock.getState().requests.length,
    };

    const allJourneysPassed = summary.journeys.length > 0 && summary.journeys.every((j) => j.passed);
    const zeroFatalErrors =
      summary.errors.pageErrors.length === 0 && summary.errors.rustPanics.length === 0;
    summary.passed = allJourneysPassed && zeroFatalErrors;
  } finally {
    await app.stop({ hardKill: false });
    await mock.close();
    summary.finishedAt = new Date().toISOString();
    writeFileSync(join(dirs.root, 'summary.json'), JSON.stringify(summary, null, 2));
    app.cleanup();
  }

  console.log(`\n=== OpenLess Real-App QA Summary (${opts.platform} / ${opts.suite}) ===`);
  for (const j of summary.journeys) {
    console.log(`  [${j.passed ? 'PASS' : 'FAIL'}] ${j.name} (${j.durationMs}ms)${j.error ? ` -> ${j.error.split('\n')[0]}` : ''}`);
  }
  console.log(`  Console errors: ${summary.errors.consoleErrors.length} | Page errors: ${summary.errors.pageErrors.length} | Rust panics: ${summary.errors.rustPanics.length}`);
  console.log(`  Peak RSS: ${summary.metrics.peakRssKiB ? `${(summary.metrics.peakRssKiB / 1024).toFixed(1)} MiB` : 'n/a'} | Evidence: ${dirs.root}`);

  if (!summary.passed) {
    process.exit(1);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
