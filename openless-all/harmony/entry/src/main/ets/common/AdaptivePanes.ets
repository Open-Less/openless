/** Widths are measured inside the shell, before symmetric page gutters. */
export class AdaptivePanes {
  static readonly RAIL: number = 86;
  static readonly GAP: number = 24;

  static directory(width: number, half: boolean): number {
    if (!Number.isFinite(width) || width < 698) return 0;
    const left = half ? (width + AdaptivePanes.RAIL - AdaptivePanes.GAP) / 2 :
      Math.min(380, Math.max(330, width * 0.36));
    return width - left - AdaptivePanes.GAP >= 320 ? left : 0;
  }
}
