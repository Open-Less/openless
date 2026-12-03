import type { WindowsInsertionMode } from './types';

export function effectiveWindowsInsertionMode(
  mode: WindowsInsertionMode | undefined,
  sendInputOnly?: boolean,
): WindowsInsertionMode {
  return mode ?? (sendInputOnly ? 'sendInput' : 'tsf');
}

/** Shows the newline-mode option for SendInput only; hidden under Paste. */
export function showWindowsSendInputNewlineMode(
  mode: WindowsInsertionMode | undefined,
  sendInputOnly?: boolean,
): boolean {
  return effectiveWindowsInsertionMode(mode, sendInputOnly) === 'sendInput';
}
