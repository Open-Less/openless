/**
 * Input-method security mode policy (IME Kit).
 *
 * The system runs an InputMethodExtensionAbility in one of two security modes
 * (official: https://developer.huawei.com/consumer/en/doc/HarmonyOS-Guides/ime-kit-security):
 * BASIC restricts capabilities that may expose user data (network, microphone,
 * pasteboard, speaker, vibration, starting other abilities, ...), FULL has no
 * such restriction. `InputMethodAbility.getSecurityMode()` is sync and returns
 * `SecurityMode` (BASIC = 0, FULL = 1, both @since 11), and
 * `on('securityModeChange', callback)` reports switches while the IME runs.
 *
 * This file is pure policy: no I/O, no storage, no engine calls, so it can be
 * executed by Node tests. Callers must treat any value other than FULL —
 * including the initial "not queried yet" state — as restricted (fail closed).
 */

/** Security mode not confirmed yet (or the query failed). Everything restricted. */
export const IME_SECURITY_UNKNOWN: number = -1;
/** IME Kit SecurityMode.BASIC. */
export const IME_SECURITY_BASIC: number = 0;
/** IME Kit SecurityMode.FULL. */
export const IME_SECURITY_FULL: number = 1;

export const IME_SECURITY_STATUS_UNKNOWN: string = '安全模式确认中';
export const IME_SECURITY_STATUS_BASIC: string = '基础模式：增强功能不可用';
export const IME_SECURITY_STATUS_FULL: string = '完整体验模式';

export class ImeSecurityPolicy {
  /** Coerces the engine value into one of the three known states; unknown fails closed. */
  static normalize(raw: number): number {
    if (raw === IME_SECURITY_BASIC) return IME_SECURITY_BASIC;
    if (raw === IME_SECURITY_FULL) return IME_SECURITY_FULL;
    return IME_SECURITY_UNKNOWN;
  }

  /** The only condition that unlocks user-data capabilities. */
  static isFullAccess(mode: number): boolean {
    return mode === IME_SECURITY_FULL;
  }

  /** BASIC and unknown both block every restricted capability. */
  static blocksRestricted(mode: number): boolean {
    return !ImeSecurityPolicy.isFullAccess(mode);
  }

  static status(mode: number): string {
    if (mode === IME_SECURITY_FULL) return IME_SECURITY_STATUS_FULL;
    if (mode === IME_SECURITY_BASIC) return IME_SECURITY_STATUS_BASIC;
    return IME_SECURITY_STATUS_UNKNOWN;
  }

  /** Public dictionary refresh downloads from the network (developer data). */
  static allowsPublicDictionary(mode: number): boolean {
    return ImeSecurityPolicy.isFullAccess(mode);
  }

  /** Cloud candidates query a network service while the user types. */
  static allowsCloudCandidates(mode: number): boolean {
    return ImeSecurityPolicy.isFullAccess(mode);
  }

  /** Voice dictation opens the microphone (and its ASR provider network). */
  static allowsMicrophone(mode: number): boolean {
    return ImeSecurityPolicy.isFullAccess(mode);
  }

  /** Reading/copying/watching the system pasteboard. */
  static allowsClipboard(mode: number): boolean {
    return ImeSecurityPolicy.isFullAccess(mode);
  }

  /** Key-click playback goes through the speaker. */
  static allowsKeySound(mode: number): boolean {
    return ImeSecurityPolicy.isFullAccess(mode);
  }
}
