import { invokeOrPreview } from '../runtime/transport';
export interface LinuxInputPluginStatus {
  installed: boolean;
  daemonRunning: boolean;
  loaded: boolean;
  insertionReady: boolean;
  hotkeysReady: boolean;
  metadataReady: boolean;
}
/** Diagnostics only: must never install, start, activate, switch or reload an IME. */
export const getLinuxInputPluginStatus = () => invokeOrPreview<LinuxInputPluginStatus>(
  'get_linux_input_plugin_status', undefined,
  () => ({ installed: false, daemonRunning: false, loaded: false, insertionReady: false, hotkeysReady: false, metadataReady: false }),
);
export interface LinuxTextAccessStatus { enabled: boolean; targetAvailable: boolean }
export const getLinuxTextAccessStatus = () => invokeOrPreview<LinuxTextAccessStatus>('get_linux_text_access_status', undefined, () => ({ enabled: false, targetAvailable: false }));
export const enableLinuxTextAccess = () => invokeOrPreview<LinuxTextAccessStatus>('enable_linux_text_access', undefined, () => { throw new Error('Desktop accessibility service unavailable'); });
export const disableLinuxTextAccess = () => invokeOrPreview<LinuxTextAccessStatus>('disable_linux_text_access', undefined, () => ({ enabled: false, targetAvailable: false }));
export interface LinuxGlobalShortcutsStatus { enabled: boolean; authorizing: boolean; shortcuts: { id: string; trigger: string }[]; error: string | null }
export const getLinuxGlobalShortcutsStatus = () => invokeOrPreview<LinuxGlobalShortcutsStatus>('get_linux_global_shortcuts_status', undefined, () => ({ enabled: false, authorizing: false, shortcuts: [], error: null }));
export const enableLinuxGlobalShortcuts = () => invokeOrPreview<LinuxGlobalShortcutsStatus>('enable_linux_global_shortcuts', undefined, () => { throw new Error('Desktop global shortcut portal unavailable'); });
export const disableLinuxGlobalShortcuts = () => invokeOrPreview<LinuxGlobalShortcutsStatus>('disable_linux_global_shortcuts', undefined, () => ({ enabled: false, authorizing: false, shortcuts: [], error: null }));
export * from '../lib/ipc/permissions';
export {
  getAndroidOverlayStatus,
  requestAndroidOverlayPermission,
  showAndroidOverlay,
  hideAndroidOverlay,
  getAndroidAccessibilityStatus,
  requestAndroidAccessibilityPermission,
} from '../lib/ipc/platform-exports';
