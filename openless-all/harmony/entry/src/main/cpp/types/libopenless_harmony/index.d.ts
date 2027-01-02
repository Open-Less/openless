/** Isolated grey-rollout actor exports. Never call from the legacy IME path. */
export const imeActorCreate: (configJson: string) => Promise<string>;
export const imeActorDispatchJson: (handle: string, frame: string) => Promise<string>;
export const imeActorDestroy: (handle: string) => Promise<string>;
/** Trusted inputSession owner only. Never pass native write grants to the candidate UI. */
export const imeActorLiveCall: (operation: string, handle: string, payload: string) => Promise<string>;
/** Read-only candidate generation through the independently pinned Core dependency. */
export const imeCandidateCreate: (configJson: string) => Promise<string>;
export const imeCandidateDispatchJson: (handle: string, frame: string) => Promise<string>;
export const imeCandidateDestroy: (handle: string) => Promise<string>;
export const initBackend: (dataDir: string, cacheDir: string) => string;
export const invoke: (command: string, args: string) => string;
export const invokeAsync: (command: string, args: string) => Promise<string>;
export const rimeAsync: (operation: string, session: string, argument: string) => Promise<string>;
export const feedPcm: (session: string, pcm: ArrayBuffer) => Promise<string>;
