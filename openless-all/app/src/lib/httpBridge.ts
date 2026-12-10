// 通用 HTTP 桥：任何 webview（Qt WebEngine / CEF / 普通浏览器）都能用。
//
// 与 `gtkBridge.ts` 的区别只在传输层：那边走 WebKit 的 message handler，
// 这边就是 `fetch` + SSE，后端是同一个 Rust 进程（`/api/invoke`、`/api/events`）。
// 命令面、参数形状、返回值约定与 Tauri/GTK 完全一致，所以页面代码不用改。
// 测试里会用假的 `window`（没有 location）导入这份模块，所以这里逐层兜底，
// 不能假设 `window.location` 一定存在。
const bridgeSearch =
  typeof window !== 'undefined' && window.location ? window.location.search : '';
export const isHttpBridge = new URLSearchParams(bridgeSearch).get('bridge') === 'http';

import { emitHostEvent, markNativeHost } from './hostEventBus';

if (isHttpBridge) markNativeHost();

declare global {
  interface Window {
    /** Per-launch secret injected by the native host, never served in public HTML. */
    __openlessToken?: string;
  }
}

function sessionToken(): string {
  const token = typeof window !== 'undefined' ? window.__openlessToken : undefined;
  if (!token) throw new Error('HTTP bridge session token unavailable');
  return token;
}

let nextId = 1;
let eventsAttached = false;

function attachEvents() {
  if (eventsAttached || typeof EventSource === 'undefined') return;
  const source = new EventSource(`/api/events?token=${encodeURIComponent(sessionToken())}`);
  eventsAttached = true;
  source.onmessage = (message) => {
    try {
      const { name, payload } = JSON.parse(message.data) as { name: string; payload: string };
      emitHostEvent(name, payload);
    } catch {
      /* 心跳或解析失败都不影响后续事件 */
    }
  };
  // EventSource 自带重连；这里只记录，避免刷屏。
  source.onerror = () => {};
}

export async function invokeHttp<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const token = sessionToken();
  attachEvents();
  const id = `r${nextId++}`;
  const response = await fetch('/api/invoke', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-OpenLess-Token': token },
    body: JSON.stringify({ id, command, args: args ?? {} }),
  });
  if (response.ok === false) {
    throw new Error(`命令 ${command} HTTP ${response.status}`);
  }
  const reply = (await response.json()) as {
    ok: boolean;
    value?: unknown;
    error?: string;
    errorCode?: string;
    retryable?: boolean;
  };
  if (!reply.ok) {
    throw Object.assign(new Error(reply.error ?? '命令失败'), {
      code: reply.errorCode,
      retryable: reply.retryable,
    });
  }
  return (reply.value ?? null) as T;
}
