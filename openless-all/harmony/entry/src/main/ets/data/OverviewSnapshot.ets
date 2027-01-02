import { ActivityDay } from './Types';

// One publication per activity response. History retention must not change these totals.
export class OverviewSnapshot {
  readonly count: number;
  readonly chars: number;
  readonly minutes: number;

  constructor(days: ActivityDay[]) {
    let count = 0;
    let chars = 0;
    let durationMs = 0;
    for (const day of days) {
      count += positive(day.count);
      chars += positive(day.chars);
      durationMs += positive(day.durationMs);
    }
    this.count = Math.floor(count);
    this.chars = Math.floor(chars);
    // Estimate at 40 typed characters/minute, excluding actual dictation time.
    this.minutes = Math.max(0, Math.floor(chars / 40 - durationMs / 60000));
  }
}

function positive(value: number | undefined): number {
  return value !== undefined && Number.isFinite(value) ? Math.max(0, value) : 0;
}
