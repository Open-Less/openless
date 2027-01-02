import { display } from '@kit.ArkUI';

// The display orientation, not the aspect ratio of a narrow split window,
// determines the inner-screen layout. Content breakpoints stay independent.
export function usesFoldRail(foldable: boolean, mode: display.FoldDisplayMode,
  status: display.FoldStatus, displayWidth: number, displayHeight: number): boolean {
  if (!foldable || !Number.isFinite(displayWidth) || !Number.isFinite(displayHeight) ||
    displayWidth <= 0 || displayHeight <= 0) return false;
  // MAIN also identifies the inner screen on clamshells. Only a closed
  // primary display is a book-style cover; SUB is an auxiliary display.
  if (mode === display.FoldDisplayMode.FOLD_DISPLAY_MODE_MAIN) {
    return status === display.FoldStatus.FOLD_STATUS_FOLDED;
  }
  return mode === display.FoldDisplayMode.FOLD_DISPLAY_MODE_FULL && displayWidth > displayHeight;
}

// Half-folded inner screen only when this window itself occupies the full
// landscape canvas; narrow split panes must not trigger half-fold chrome.
export function usesFoldHalf(foldable: boolean, mode: display.FoldDisplayMode,
  status: display.FoldStatus, displayWidth: number, displayHeight: number,
  windowWidth: number, windowHeight: number): boolean {
  if (!foldable || mode !== display.FoldDisplayMode.FOLD_DISPLAY_MODE_FULL ||
    status !== display.FoldStatus.FOLD_STATUS_HALF_FOLDED ||
    !Number.isFinite(displayWidth) || !Number.isFinite(windowWidth) ||
    !Number.isFinite(windowHeight) || displayWidth <= 0 || windowHeight <= 0) return false;
  if (!(displayWidth > displayHeight) || !(windowWidth > windowHeight)) return false;
  return windowWidth >= displayWidth * 0.95;
}
