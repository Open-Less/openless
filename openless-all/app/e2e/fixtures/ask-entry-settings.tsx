import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { createRoot } from 'react-dom/client';
import { useState } from 'react';
import type { AskEntrySettings } from '../../src/features/settings/sections/askEntrySettings';
import { mockSettings } from '../../src/lib/ipc/mock-data';
import { getPreviewProfile } from '../../src/preview/profiles';
import '../../src/styles/tokens.css';
import '../../src/styles/global.css';
import '../../src/styles/overlays.css';
import '../../src/styles/refinements.css';

const params = new URLSearchParams(location.search);
const settingsKey = 'fixture.askEntrySettings';
const writes: Partial<AskEntrySettings>[] = [];
let microphoneReads = 0;
let microphoneStatus = 'denied';
let permissionRequests = 0;
let settingsOpened = 0;
let finishWrite: ((failed: boolean) => void) | undefined;
let showControls = (_open: boolean) => {};
const permissionWrites: unknown[] = [];
const fixture = {
  writes,
  permissionWrites,
  openControls: () => showControls(true),
  closeControls: () => showControls(false),
  microphoneReads: () => microphoneReads,
  permissionRequests: () => permissionRequests,
  settingsOpened: () => settingsOpened,
  grantMicrophone: () => { microphoneStatus = 'granted'; },
  hasPendingWrite: () => finishWrite !== undefined,
  finish(failed: boolean) {
    if (!finishWrite) throw new Error('No pending Ask settings write');
    const finish = finishWrite;
    finishWrite = undefined;
    finish(failed);
  },
};
export type AskEntrySettingsFixture = typeof fixture;
Object.assign(window, { askEntrySettingsFixture: fixture });

localStorage.setItem('ol.locale', 'en');
const profile = getPreviewProfile('mac');
mockWindows('main');
mockIPC(
  (command, args) => {
    switch (command) {
      case 'check_microphone_permission':
        microphoneReads++;
        return microphoneStatus;
      case 'request_microphone_permission':
        permissionRequests++;
        return microphoneStatus;
      case 'check_accessibility_permission': return 'granted';
      case 'get_hotkey_status': return { state: 'installed' };
      case 'get_windows_ime_status': return { state: 'notWindows' };
      case 'check_network': return { online: true, latencyMs: 1 };
      case 'open_system_settings': settingsOpened++; return;
      case 'get_startup_snapshot':
        return { backend: { running: true }, contractVersion: '2.0.0' };
      case 'get_platform_capabilities':
        return profile.capabilities;
      case 'get_hotkey_capability':
        return profile.hotkeyCapability;
      case 'get_settings_snapshot':
        return { preferences: { ...mockSettings, qaSaveHistory: true }, revision: 1 };
      case 'set_remote_locale':
      case 'plugin:app|set_app_theme':
        return undefined;
      case 'experimental_asr_status':
        return [];
      case 'ask_get_context_permission':
        return localStorage.getItem('fixture.askContext') !== 'false';
      case 'ask_set_context_permission': {
        const { allowed } = args as { allowed: boolean };
        localStorage.setItem('fixture.askContext', String(allowed));
        if (!allowed) {
          const permissions = JSON.parse(localStorage.getItem('fixture.askReadPermissions') ?? '{}');
          localStorage.setItem('fixture.askReadPermissions', JSON.stringify({ ...permissions, browserSelection: false }));
        }
        return;
      }
      case 'ask_get_read_permissions':
        return JSON.parse(localStorage.getItem('fixture.askReadPermissions') ?? '{"browserTab":false,"browserSelection":false,"voiceHistory":false}');
      case 'ask_set_read_permissions': {
        const { permissions } = args as { permissions: { browserTab: boolean; voiceHistory: boolean } };
        permissionWrites.push(permissions);
        const commit = () => {
          localStorage.setItem('fixture.askReadPermissions', JSON.stringify(permissions));
          return permissions;
        };
        if (!params.has('deferPermissions')) return commit();
        return new Promise((resolve, reject) => {
          finishWrite = (failed) => failed ? reject(new Error('Permission save failed')) : resolve(commit());
        });
      }
      case 'ask_get_entry_settings': {
        const stored = localStorage.getItem(settingsKey);
        if (!stored && params.has('failRead')) throw new Error('Fixture storage is not readable');
        return stored
          ? JSON.parse(stored)
          : { autoVoiceOnOpen: true, intentMode: 'separateModel' };
      }
      case 'ask_set_entry_settings': {
        const { settings } = args as { settings: Partial<AskEntrySettings> };
        writes.push(settings);
        const commit = () => {
          const stored = localStorage.getItem(settingsKey);
          const previous: AskEntrySettings = stored
            ? JSON.parse(stored)
            : { autoVoiceOnOpen: true, intentMode: 'separateModel' };
          const committed = { ...previous, ...settings };
          localStorage.setItem(settingsKey, JSON.stringify(committed));
          return committed;
        };
        if (!params.has('defer')) return commit();
        return new Promise((resolve, reject) => {
          finishWrite = (failed) =>
            failed ? reject(new Error('Fixture storage is not writable')) : resolve(commit());
        });
      }
      default:
        throw new Error(`Unexpected fixture command: ${command}`);
    }
  },
  { shouldMockEvents: true },
);

const { i18nReady } = await import('../../src/i18n');
const { HotkeySettingsProvider } = await import('../../src/data/preferences');
const { SettingsModal } = await import('../../src/features/settings/shell/SettingsModal');
const { AppViewport } = await import('../../src/ui/layout/AppViewport');
const { InteractionProvider } = await import('../../src/ui/overlays/InteractionProvider');
const { TooltipProvider } = await import('../../src/ui/overlays/Tooltip');
const { AskEntrySettingsSection } = await import('../../src/features/settings/sections/AskEntrySettingsSection');
const { AskHistorySection } = await import('../../src/features/settings/sections/AskHistorySection');
await i18nReady;

// Retained controls are exercised in isolation while the product entry is hidden.
function SettingsFixture() {
  const [controls, setControls] = useState(false);
  showControls = setControls;
  return controls ? <>
    <h1>Ask Anything</h1>
    <AskEntrySettingsSection />
    <AskHistorySection compact />
  </> : <SettingsModal os="mac" onClose={() => undefined} />;
}

createRoot(document.getElementById('root')!).render(
  <AppViewport>
    <InteractionProvider>
      <TooltipProvider>
        <HotkeySettingsProvider>
          <SettingsFixture />
        </HotkeySettingsProvider>
      </TooltipProvider>
    </InteractionProvider>
  </AppViewport>,
);
