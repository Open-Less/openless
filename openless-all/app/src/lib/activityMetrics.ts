// Aggregates 7/30-day period metrics from the activity store (not capped history).

import type { ActivityDay } from './types';

export const ACTIVITY_PERIODS = [7, 30] as const;
export type ActivityPeriod = (typeof ACTIVITY_PERIODS)[number];

export const ACTIVITY_METRICS = ['count', 'chars', 'duration'] as const;
export type ActivityMetric = (typeof ACTIVITY_METRICS)[number];

export interface ActivityBucket {
  /** Local date YYYY-MM-DD, same format as the keys written by the backend's chrono::Local. */
  date: string;
  value: number;
}

export interface PeriodSeries {
  /** Length always equals days, ascending by date, last one is today. Days without data are filled with 0. */
  buckets: ActivityBucket[];
  total: number;
  dailyAverage: number;
}

/** Formats a local YYYY-MM-DD date key matching backend chrono::Local. */
export function localDateKey(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function readMetric(day: ActivityDay, metric: ActivityMetric): number {
  switch (metric) {
    case 'count':
      return day.count;
    case 'chars':
      return day.chars ?? 0;
    case 'duration':
      return day.durationMs ?? 0;
  }
}

/** Builds a continuous `days`-length series ending today, filling gaps with 0. */
export function buildPeriodSeries(
  activity: readonly ActivityDay[],
  days: number,
  metric: ActivityMetric,
  today: Date = new Date(),
): PeriodSeries {
  const byDate = new Map<string, ActivityDay>();
  for (const day of activity) byDate.set(day.date, day);

  const buckets: ActivityBucket[] = [];
  let total = 0;
  for (let offset = days - 1; offset >= 0; offset--) {
    const date = new Date(today);
    date.setHours(0, 0, 0, 0);
    date.setDate(date.getDate() - offset);
    const key = localDateKey(date);
    const day = byDate.get(key);
    const value = day ? readMetric(day, metric) : 0;
    total += value;
    buckets.push({ date: key, value });
  }

  return { buckets, total, dailyAverage: days > 0 ? total / days : 0 };
}
