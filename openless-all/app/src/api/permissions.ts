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
export const getLinuxInputPluginStatus = () =>
  invokeOrPreview<LinuxInputPluginStatus>('get_linux_input_plugin_status', undefined, () => ({
    installed: false,
    daemonRunning: false,
    loaded: false,
    insertionReady: false,
    hotkeysReady: false,
    metadataReady: false,
  }));
export interface LinuxTextAccessStatus {
  enabled: boolean;
  targetAvailable: boolean;
}
export const getLinuxTextAccessStatus = () =>
  invokeOrPreview<LinuxTextAccessStatus>('get_linux_text_access_status', undefined, () => ({
    enabled: false,
    targetAvailable: false,
  }));
export const enableLinuxTextAccess = () =>
  invokeOrPreview<LinuxTextAccessStatus>('enable_linux_text_access', undefined, () => {
    throw new Error('Desktop accessibility service unavailable');
  });
export const disableLinuxTextAccess = () =>
  invokeOrPreview<LinuxTextAccessStatus>('disable_linux_text_access', undefined, () => ({
    enabled: false,
    targetAvailable: false,
  }));
export interface LinuxGlobalShortcutsStatus {
  enabled: boolean;
  authorizing: boolean;
  shortcuts: { id: string; trigger: string }[];
  error: string | null;
}
export const getLinuxGlobalShortcutsStatus = () =>
  invokeOrPreview<LinuxGlobalShortcutsStatus>(
    'get_linux_global_shortcuts_status',
    undefined,
    () => ({ enabled: false, authorizing: false, shortcuts: [], error: null }),
  );
export const enableLinuxGlobalShortcuts = () =>
  invokeOrPreview<LinuxGlobalShortcutsStatus>('enable_linux_global_shortcuts', undefined, () => {
    throw new Error('Desktop global shortcut portal unavailable');
  });
export const disableLinuxGlobalShortcuts = () =>
  invokeOrPreview<LinuxGlobalShortcutsStatus>('disable_linux_global_shortcuts', undefined, () => ({
    enabled: false,
    authorizing: false,
    shortcuts: [],
    error: null,
  }));
export interface LinuxIBusStatus {
  registered: boolean;
  selected: boolean;
}
export interface LinuxRemoteDesktopStatus {
  enabled: boolean;
  authorizing: boolean;
  restoreTokenStored: boolean;
  requiresExplicitAuthorization: boolean;
  lastAttemptFailed: boolean;
}
const remotePreview = (): LinuxRemoteDesktopStatus => ({
  enabled: false,
  authorizing: false,
  restoreTokenStored: false,
  requiresExplicitAuthorization: true,
  lastAttemptFailed: false,
});
export const getLinuxIBusStatus = () =>
  invokeOrPreview<LinuxIBusStatus>('get_linux_ibus_status', undefined, () => ({
    registered: false,
    selected: false,
  }));
export const enableLinuxIBus = () =>
  invokeOrPreview<LinuxIBusStatus>('enable_linux_ibus', undefined, () => {
    throw new Error('IBus engine unavailable');
  });
export const disableLinuxIBus = async () => {
  await invokeOrPreview('disable_linux_ibus', undefined, () => undefined);
  return getLinuxIBusStatus();
};
export const getLinuxRemoteDesktopStatus = () =>
  invokeOrPreview<LinuxRemoteDesktopStatus>(
    'get_linux_remote_desktop_status',
    undefined,
    remotePreview,
  );
export const enableLinuxRemoteDesktop = () =>
  invokeOrPreview<LinuxRemoteDesktopStatus>('enable_linux_remote_desktop', undefined, () => {
    throw new Error('RemoteDesktop portal unavailable');
  });
export const disableLinuxRemoteDesktop = async () => {
  await invokeOrPreview('disable_linux_remote_desktop', undefined, () => undefined);
  return getLinuxRemoteDesktopStatus();
};
export * from '../lib/ipc/permissions';
export {
  getAndroidOverlayStatus,
  requestAndroidOverlayPermission,
  showAndroidOverlay,
  hideAndroidOverlay,
  getAndroidAccessibilityStatus,
  requestAndroidAccessibilityPermission,
} from '../lib/ipc/platform-exports';
