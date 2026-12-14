import { isTauri, invokeOrMock, requireBackendReady } from './shared';
import { isHarmonyRuntime, isLinuxHost, isPreviewHost } from '../../runtime/environment';
import { isAndroid } from '../../runtime/platform';

export { isTauri };

export async function openExternal(url: string): Promise<void> {
  if (isHarmonyRuntime() || isLinuxHost()) {
    await invokeOrMock<void>('open_external_url', { url }, () => undefined);
    return;
  }
  if (isPreviewHost()) {
    window.open(url, '_blank', 'noopener,noreferrer');
    return;
  }
  await requireBackendReady();
  try {
    const { open } = await import('@tauri-apps/plugin-shell');
    await open(url);
    return;
  } catch (error) {
    console.warn('[external-open] shell plugin failed', error);
  }
  try {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('open_external_url', { url });
    return;
  } catch (error) {
    console.warn('[external-open] native fallback failed', error);
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}

/** Export the current session log to a user-chosen path (or public Downloads on Android); returns the path or null. */
export async function exportErrorLog(suggestedFileName: string): Promise<string | null> {
  if (isHarmonyRuntime())
    return invokeOrMock<string | null>(
      'export_harmony_error_log',
      { fileName: suggestedFileName },
      () => null,
    );
  if (isLinuxHost()) {
    const result = await invokeOrMock<{ written: string }>(
      'export_error_log',
      { fileName: suggestedFileName },
      () => {
        throw new Error('Linux bridge unavailable');
      },
    );
    return result.written;
  }
  if (isPreviewHost()) {
    return `~/Downloads/${suggestedFileName}`;
  }
  if (isAndroid()) {
    return invokeOrMock<string>(
      'export_error_log_to_downloads',
      { fileName: suggestedFileName },
      () => `~/Downloads/${suggestedFileName}`,
    );
  }
  await requireBackendReady();
  const { save } = await import('@tauri-apps/plugin-dialog');
  const target = await save({
    defaultPath: suggestedFileName,
    filters: [{ name: 'Log', extensions: ['log', 'txt'] }],
  });
  if (!target) return null;
  await invokeOrMock<void>('export_error_log', { targetPath: target }, () => undefined);
  return target;
}

/** Forward frontend errors to the Rust openless.log via IPC without throwing. */
export async function logClientError(message: string): Promise<void> {
  try {
    await invokeOrMock<void>('log_client_error', { message }, () => undefined);
  } catch (error) {
    console.warn('[log-client-error] failed to forward error to app log', error);
  }
}

/** Debug-only probe of text around the foreground cursor after delayMs. */
export async function debugReadCursorContext(
  delayMs: number,
): Promise<import('../types').HostDocumentReadResult> {
  if (isHarmonyRuntime()) throw new Error('鸿蒙跨应用文字读取尚未接入');
  return invokeOrMock('debug_read_cursor_context', { delayMs }, () => {
    throw new Error('Host document access is unavailable in browser preview');
  });
}

export interface HotwordRequest {
  id: string;
  provider: string;
  sentAt: number;
  candidates: number;
  fields: { name: string; count: number; words: string[] }[];
}

export function debugAsrHotwords(
  action: 'start' | 'read' | 'stop',
  captureId: string,
): Promise<HotwordRequest[] | null> {
  return invokeOrMock('debug_asr_hotwords', { action, captureId }, () =>
    action === 'stop' ? null : [],
  );
}
