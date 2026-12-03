import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import { isLinuxHost } from '../runtime/environment';
import { usePopupViewport } from '../ui/layout/AppViewport';

import { Icon } from './Icon';
import { Popover } from '@base-ui/react/popover';
import { Collapse } from './ui/Disclosure';
import { useTranslation } from 'react-i18next';
import {
  chordModifiersFromPressedCodes,
  formatComboParts,
  MODIFIER_CHORD_PRIMARY,
  modifiersFromPressedCodes,
} from '../lib/hotkey';
import {
  primaryFromKeyboardEvent,
  formatShortcutSaveError,
  shortcutFromMouseEvent,
} from '../lib/hotkeyRecorder';
import { KbdGroup } from './Kbd';
import { setShortcutRecordingActive, validateShortcutBinding } from '../lib/ipc';
import type { ShortcutBinding } from '../lib/types';
import { Button } from '../ui/controls/Button';
import { Tooltip } from '../ui/overlays/Tooltip';

let captureQueue: Promise<void> = Promise.resolve();

export function ShortcutRecorder({
  value,
  onSave,
  disabled = false,
  onDisable,
  disableLabel,
  onReset,
  resetLabel,
  comboOnly = false,
  sideSpecificModifiers = false,
  allowMouseButtons = false,
}: {
  value: ShortcutBinding | null;
  onSave: (binding: ShortcutBinding) => Promise<void>;
  disabled?: boolean;
  /** When provided, the menu's Disable is clickable (shortcuts that may be disabled, e.g. QA / style switch). */
  onDisable?: () => void | Promise<void>;
  disableLabel?: string;
  /** When provided, renders Reset in the menu — restores the shortcut's default binding. */
  onReset?: () => void | Promise<void>;
  resetLabel?: string;
  /** Combos only (modifier+key / function key); reject lone modifiers since global hotkeys can't register them. */
  comboOnly?: boolean;
  /** Dictation start/stop only: record side-specific modifiers like cmd-left / ctrl-right. */
  sideSpecificModifiers?: boolean;
  /** Windows dictation only; other shortcut consumers cannot install mouse hooks. */
  allowMouseButtons?: boolean;
}) {
  const { boundary, container } = usePopupViewport();
  const { t } = useTranslation();
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const assigned = Boolean(value?.primary.trim());
  const nativeError =
    error &&
    ['Permission', 'Busy', 'Unavailable', 'Changed'].find((kind) =>
      error.includes(`macDictationKey${kind}`),
    );
  const pendingModifier = useRef<ShortcutBinding | null>(null);
  const pendingTimer = useRef<number | null>(null);
  const pressedCodes = useRef<Set<string>>(new Set());
  const saving = useRef(false);
  const [nativeReady, setNativeReady] = useState(false);
  const linux = isLinuxHost();
  const linuxDraft = useRef<ShortcutBinding | null>(null);
  const linuxKeys = useRef(new Set<string>());
  const recordingRef = useRef<HTMLDivElement>(null);

  const clearPressedCodes = () => {
    pressedCodes.current.clear();
  };

  const clearPendingModifier = () => {
    if (pendingTimer.current !== null) {
      window.clearTimeout(pendingTimer.current);
      pendingTimer.current = null;
    }
    pendingModifier.current = null;
  };

  const resetRecordingState = () => {
    clearPendingModifier();
    clearPressedCodes();
    linuxDraft.current = null;
    linuxKeys.current.clear();
  };

  useEffect(
    () => () => {
      resetRecordingState();
    },
    [],
  );

  useEffect(() => {
    if (!disabled || !recording) return;
    setRecording(false);
    resetRecordingState();
  }, [disabled, recording]);

  const finish = async (binding: ShortcutBinding) => {
    if (saving.current) return;
    saving.current = true;
    try {
      await validateShortcutBinding(binding);
      await onSave(binding);
      resetRecordingState();
      setRecording(false);
      setError(null);
    } catch (reason) {
      setError(formatShortcutSaveError(reason, t('settings.recording.shortcutSaveFailed')));
    } finally {
      saving.current = false;
    }
  };

  // The browser doesn't deliver Fn keydown: subscribe to the Rust CGEventTap-forwarded
  // event before activating backend recording, so a Fn pressed right as recording
  // starts can't arrive before the listener is registered. Read finish via ref so the
  // effect doesn't re-register on finish identity changes.
  const finishRef = useRef(finish);
  finishRef.current = finish;
  useEffect(() => {
    if (!recording) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    const owner = linux ? crypto.randomUUID() : undefined;
    let aliveTimer: number | undefined;
    // Serialize begin/renew/end even across StrictMode cleanup. A late close is
    // scoped to its own owner and cannot release another component's capture.
    const setCapture = (active: boolean) => {
      const op = captureQueue.then(() => setShortcutRecordingActive(active, owner));
      captureQueue = op.catch(() => {});
      return op;
    };
    const abortCapture = (reason: unknown) => {
      if (cancelled) return;
      setError(formatShortcutSaveError(reason, 'Could not capture shortcut'));
      setRecording(false);
      resetRecordingState();
    };
    void (async () => {
      if (!linux) {
        try {
          const { listen } = await import('@tauri-apps/api/event');
          const handle = await listen('fn-shortcut-pressed', () => {
            if (!cancelled) void finishRef.current({ primary: 'Fn', modifiers: [] });
          });
          if (cancelled) handle(); else unlisten = handle;
        } catch (error) { console.warn('[shortcut] fn-shortcut-pressed listener failed', error); }
      }
      if (cancelled) return;
      try {
        await setCapture(true);
        if (!cancelled && linux) {
          setNativeReady(true);
          aliveTimer = window.setInterval(() => { void setCapture(true).catch(abortCapture); }, 10_000);
        }
      } catch (error) {
        if (linux) abortCapture(error);
        else console.warn('[shortcut] recording state sync failed', error);
      }
    })();
    const onMouseDown = (e: MouseEvent) => {
      if (cancelled || !allowMouseButtons) return;
      const binding = shortcutFromMouseEvent(e);
      if (!binding) return;
      e.preventDefault();
      e.stopPropagation();
      clearPendingModifier();
      void finishRef.current(binding);
    };
    const onBlur = () => { if (linux) { resetRecordingState(); setRecording(false); } };
    window.addEventListener('blur', onBlur);
    window.addEventListener('mousedown', onMouseDown, true);
    return () => {
      cancelled = true;
      unlisten?.();
      window.removeEventListener('blur', onBlur);
      window.removeEventListener('mousedown', onMouseDown, true);
      window.clearInterval(aliveTimer);
      void setCapture(false).catch((error) => console.warn('[shortcut] capture release failed', error));
    };
  }, [recording, allowMouseButtons, linux]);

  /** The displayed key is the single recording entry point. */
  const startRecording = () => {
    if (disabled || recording) return;
    setError(null);
    resetRecordingState();
    setNativeReady(false);
    setRecording(true);
  };

  const onKeyDown = (e: globalThis.KeyboardEvent) => {
    if (!recording || disabled) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') {
      setRecording(false);
      setError(null);
      resetRecordingState();
      return;
    }
    if (linux) {
      if (!nativeReady || e.repeat || !e.code) return;
      linuxKeys.current.add(e.code);
      if (isModifierKey(e.key)) {
        pressedCodes.current.add(e.code);
        if (!comboOnly && !linuxDraft.current) {
          const primary = modifierPrimaryFromCode(e.code, e.key);
          if (primary) linuxDraft.current = { primary, modifiers: [] };
        }
        const chord = chordModifiersFromPressedCodes(pressedCodes.current);
        if (sideSpecificModifiers && chord.length >= 2) linuxDraft.current = { primary: MODIFIER_CHORD_PRIMARY, modifiers: chord };
      } else {
        const primary = primaryFromKeyboardEvent(e);
        if (primary) linuxDraft.current = { primary, modifiers: modifiersFromPressedCodes(pressedCodes.current, sideSpecificModifiers) };
      }
      return;
    }
    if (isModifierKey(e.key)) {
      pressedCodes.current.add(e.code);
      if (comboOnly) {
        return;
      }
      if (sideSpecificModifiers) {
        const modifiers = chordModifiersFromPressedCodes(pressedCodes.current);
        if (modifiers.length >= 2) {
          clearPendingModifier();
          const binding = { primary: MODIFIER_CHORD_PRIMARY, modifiers };
          pendingModifier.current = binding;
          pendingTimer.current = window.setTimeout(() => {
            if (pendingModifier.current === binding) {
              void finish(binding);
            }
          }, 650);
          return;
        }
      }
      const primary = modifierPrimaryFromCode(e.code, e.key);
      if (!primary || pendingModifier.current?.primary === primary) return;
      clearPendingModifier();
      const binding = { primary, modifiers: [] };
      pendingModifier.current = binding;
      pendingTimer.current = window.setTimeout(() => {
        if (pendingModifier.current?.primary === primary) {
          void finish(binding);
        }
      }, 650);
      return;
    }
    clearPendingModifier();
    const primary = primaryFromKeyboardEvent(e);
    if (primary) {
      void finish({
        primary,
        modifiers: modifiersFromPressedCodes(pressedCodes.current, sideSpecificModifiers),
      });
    }
  };

  const onKeyUp = (e: globalThis.KeyboardEvent) => {
    if (!recording || disabled) return;
    if (linux) {
      if (!linuxKeys.current.delete(e.code)) return;
      e.preventDefault(); e.stopPropagation();
      pressedCodes.current.delete(e.code);
      if (linuxKeys.current.size === 0 && linuxDraft.current) {
        const binding = linuxDraft.current;
        linuxDraft.current = null;
        void finish(binding);
      }
      return;
    }
    if (!isModifierKey(e.key)) return;
    e.preventDefault();
    e.stopPropagation();
    pressedCodes.current.delete(e.code);
    if (comboOnly) return;
    if (pendingModifier.current?.primary === MODIFIER_CHORD_PRIMARY) {
      const binding = pendingModifier.current;
      clearPendingModifier();
      void finish(binding);
      return;
    }
    const primary = modifierPrimaryFromCode(e.code, e.key);
    if (primary && pendingModifier.current?.primary === primary) {
      const binding = pendingModifier.current;
      clearPendingModifier();
      void finish(binding);
    }
  };

  const keyHandlers = useRef({ down: onKeyDown, up: onKeyUp });
  keyHandlers.current = { down: onKeyDown, up: onKeyUp };
  useLayoutEffect(() => {
    if (!recording || disabled) return;
    // Shortcut capture cannot depend on focus arriving after a portaled popup
    // opens (or reopens during its exit). Own keys before any surrounding UI.
    const down = (event: globalThis.KeyboardEvent) => keyHandlers.current.down(event);
    const up = (event: globalThis.KeyboardEvent) => keyHandlers.current.up(event);
    window.addEventListener('keydown', down, true);
    window.addEventListener('keyup', up, true);
    return () => {
      window.removeEventListener('keydown', down, true);
      window.removeEventListener('keyup', up, true);
    };
  }, [recording, disabled]);

  const doReset = async () => {
    setError(null);
    try {
      await onReset?.();
    } catch (reason) {
      setError(formatShortcutSaveError(reason, t('settings.recording.shortcutSaveFailed')));
    }
  };

  const doDisable = async () => {
    setError(null);
    try {
      await onDisable?.();
    } catch (reason) {
      setError(formatShortcutSaveError(reason, t('settings.recording.shortcutSaveFailed')));
    }
  };

  const rootStyle: CSSProperties = {
    display: 'flex',
    flexDirection: 'column',
    gap: 6,
    width: 'fit-content',
    maxWidth: '100%',
  };
  const recorderRowStyle: CSSProperties = {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    flexWrap: 'wrap',
    width: 'fit-content',
    maxWidth: '100%',
  };
  return (
    <div style={rootStyle} className="ol-shortcut-recorder">
      <Popover.Root
        open={recording}
        onOpenChange={(next) => {
          if (next) startRecording();
          else {
            setRecording(false);
            setError(null);
            resetRecordingState();
          }
        }}
      >
        <div style={recorderRowStyle}>
          <Popover.Trigger
            render={<Button variant="ghost" size="sm" />}
            className="ol-shortcut-binding"
            disabled={disabled}
            onClick={startRecording}
            aria-label={t('settings.recording.comboRecordBtn')}
            title={t('settings.recording.comboRecordBtn')}
          >
            {assigned && value ? (
              <KbdGroup keys={formatComboParts(value).map((key) => key.replace('⌃', 'Ctrl'))} />
            ) : (
              <span>＋</span>
            )}
          </Popover.Trigger>
          {onReset && (
            <Tooltip
              content={resetLabel ?? t('settings.recording.comboResetBtn')}
              placement="top"
              trigger={
                <Button
                  variant="secondary"
                  size="sm"
                  iconOnly
                  onClick={() => void doReset()}
                  disabled={disabled || recording}
                  aria-label={resetLabel ?? t('settings.recording.comboResetBtn')}
                />
              }
            >
              <Icon name="refresh" size={13} />
            </Tooltip>
          )}
          {onDisable && (
            <Button
              variant="ghost"
              size="sm"
              iconOnly
              onClick={() => void doDisable()}
              disabled={disabled || recording}
              title={disableLabel ?? t('common.clear')}
              aria-label={disableLabel ?? t('common.clear')}
            >
              <Icon name="close" size={13} />
            </Button>
          )}
        </div>
        <Popover.Portal container={container} className="ol-popup-portal">
          <Popover.Positioner
            className="ol-select-positioner"
            positionMethod="fixed"
            collisionBoundary={boundary}
            side="bottom"
            collisionAvoidance={{ side: 'flip', align: 'shift', fallbackAxisSide: 'none' }}
            align="start"
            sideOffset={8}
            collisionPadding={8}
          >
            <Popover.Popup
              className="ol-select-popup ol-shortcut-popup"
              initialFocus={recordingRef}
              aria-label={t('settings.recording.comboRecordBtn')}
            >
              <div tabIndex={-1} ref={recordingRef} className="ol-shortcut-recording">
                {linux && !nativeReady ? '…' : t('settings.recording.comboRecordHint')}
                <small>
                  Esc · {t('common.cancel')}
                  {allowMouseButtons && <> · {t('settings.recording.mouseSideHint')}</>}
                </small>
              </div>
              {error && (
                <div role="alert" style={{ fontSize: 12, color: 'var(--ol-err)' }}>
                  {nativeError ? t(`macDictationKey.${nativeError}`) : error}
                </div>
              )}
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
      <Collapse open={!!error && !recording}>
        <div role="alert" style={{ fontSize: 12, color: 'var(--ol-err)' }}>
          {nativeError ? t(`macDictationKey.${nativeError}`) : error}
        </div>
      </Collapse>
    </div>
  );
}

function isModifierKey(key: string): boolean {
  return key === 'Control' || key === 'Alt' || key === 'Shift' || key === 'Meta';
}

function modifierPrimaryFromCode(code: string, key: string): string {
  if (code === 'ShiftLeft') return 'LeftShift';
  if (code === 'ShiftRight') return 'RightShift';
  if (code === 'ControlRight') return 'RightControl';
  if (code === 'ControlLeft') return 'LeftControl';
  if (code === 'AltRight') return 'RightOption';
  if (code === 'AltLeft') return 'LeftOption';
  if (code === 'MetaRight') return 'RightCommand';
  if (code === 'MetaLeft') return 'LeftCommand';
  if (key === 'Shift') return 'Shift';
  return '';
}
