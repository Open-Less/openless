let calls: Array<{ command: string; args?: Record<string, unknown> }> = [];
let cancelFails = false;
let currentSessionId: string | null = null;

export {};

Object.defineProperty(globalThis, 'window', {
  configurable: true,
  value: {
    __TAURI_INTERNALS__: {
      invoke: async (command: string, args?: Record<string, unknown>) => {
        if (command === 'get_startup_snapshot') {
          return { contractVersion: '2.0.0', backend: { running: true } };
        }
        calls.push({ command, args });
        if (command === 'get_voice_edit_state' && !currentSessionId) return null;
        if (command === 'cancel_voice_edit_session') {
          if (cancelFails) throw new Error('cancel failed');
          currentSessionId = null;
          return null;
        }
        return {
          sessionId: currentSessionId,
          phase: 'preview',
          context: null,
          target: { kind: 'full_field' },
        };
      },
    },
  },
});

try {
  const { cancelAndCloseVoiceEditSession } = await import('./voice-edit-session');

  calls = [];
  cancelFails = true;
  try {
    await cancelAndCloseVoiceEditSession('session-1');
    throw new Error('cancellation failure must reject close');
  } catch (error) {
    if (!(error instanceof Error) || error.message !== 'cancel failed') throw error;
  }
  if (calls.length !== 1 || calls[0].command !== 'cancel_voice_edit_session') {
    throw new Error('failed cancellation must preserve the visible panel');
  }

  calls = [];
  cancelFails = false;
  currentSessionId = 'starting-session';
  await cancelAndCloseVoiceEditSession();
  if (
    calls.map(({ command }) => command).join(',') !==
    'get_voice_edit_state,cancel_voice_edit_session,voice_edit_window_close'
  ) {
    throw new Error('close must query and cancel a pending startup before hiding');
  }
  if (
    calls[1].args?.sessionId !== 'starting-session' ||
    calls[2].args?.sessionId !== 'starting-session'
  ) {
    throw new Error('close must bind cancellation to the captured session');
  }
} finally {
  Reflect.deleteProperty(globalThis, 'window');
}

console.log('voice-edit-session.test.ts passed');
