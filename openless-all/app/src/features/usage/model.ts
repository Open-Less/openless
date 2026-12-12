import type { DictationSession } from '../../api/contracts';
import type { ServiceUsageRecord } from '../../api/usage';
import {
  summarizeReportedUsage,
  formatUsageNumber,
  summarizeCacheUsage,
  summarizeCacheUsageByModel,
  summarizeModelUsageByPurpose,
} from '../../lib/serviceUsageMetrics';

export type UsageStageKind = 'asr' | 'postprocess' | 'translation' | 'multimodal';

export interface UsageMetricItem {
  id: string;
  icon: string;
  label: string;
  value: string;
  exact?: string;
  empty: boolean;
  badge?: string;
  badgeTitle?: string;
}

export interface UsageServiceItem {
  key: string;
  stage: string;
  stageKind: UsageStageKind;
  provider: string;
  model: string | null;
  count: number;
  share: number;
}

export function buildUsageDashboard(
  rows: DictationSession[] | null,
  reports: ServiceUsageRecord[] | null,
  days: number,
  text: (cn: string, en: string) => string,
  now = Date.now(),
) {
  const historyUnavailable = rows === null;
  const ledgerUnavailable = reports === null;
  const reportedRows = rows ?? [];
  rows = reportedRows;
  const displayCount = (count: number) => (historyUnavailable ? '—' : formatUsageNumber(count));
  let asrCount = 0;
  let llmCount = 0;
  let omniCount = 0;
  let totalDurationMs = 0;
  let hasMissingDuration = false;
  for (const row of rows) {
    if (row.pipelineMode === 'multimodal') {
      if (row.llmProvider) omniCount += 1;
    } else {
      if (row.asrProvider) asrCount += 1;
      if (row.llmProvider) llmCount += 1;
    }
    if (row.durationMs == null) {
      hasMissingDuration = true;
    } else {
      totalDurationMs += row.durationMs;
    }
  }
  const {
    rows: reported,
    totals,
  } = summarizeReportedUsage(reports ?? [], now - days * 86_400_000, now);
  const cacheSummary = summarizeCacheUsage(reported);
  const cacheRate = cacheSummary.rate;
  const cacheGroups = summarizeCacheUsageByModel(reported);
  const cachePercent = (rate: number | null) =>
    rate === null ? '—' : `${(rate * 100).toFixed(1)}%`;
  const seconds = totalDurationMs / 1000;
  const durationDisplay =
    historyUnavailable || hasMissingDuration
      ? '—'
      : seconds > 0 && seconds < 60
        ? `${Math.round(seconds)} ${text('秒', 'sec')}`
        : `${Math.round(seconds / 60)} ${text('分钟', 'min')}`;
  const cacheRateText = cacheRate === null ? '—' : `${(cacheRate * 100).toFixed(1)}%`;
  const cacheRateTitle =
    cacheRate === null
      ? text(
          '缺少可比较的缓存数据（含旧记录）',
          'Comparable cache data unavailable, including legacy records',
        )
      : text(
          '可比较报告的输入 Token 缓存占比，按 Token 量加权',
          'Cached share of input tokens from comparable reports, weighted by token count',
        );
  const metricItems: UsageMetricItem[] = [
    {
      id: 'asr',
      icon: 'mic',
      label: text('语音识别记录', 'ASR records'),
      value: displayCount(asrCount),
      exact: historyUnavailable ? undefined : String(asrCount),
      empty: historyUnavailable,
    },
    {
      id: 'llm',
      icon: 'sparkle',
      label: text('文字处理记录', 'Text processing records'),
      value: formatUsageNumber(llmCount),
      exact: String(llmCount),
      empty: false,
    },
    {
      id: 'multimodal',
      icon: 'layout',
      label: text('多模态记录', 'Multimodal records'),
      value: displayCount(omniCount),
      exact: String(omniCount),
      empty: historyUnavailable,
    },
    {
      id: 'tts',
      icon: 'play',
      label: text('TTS 用量', 'TTS usage'),
      value: '—',
      empty: true,
    },
    {
      id: 'inputTokens',
      icon: 'download',
      label: text('已报告输入 Token', 'Reported input tokens'),
      value: formatUsageNumber(totals.input),
      exact: totals.input?.toLocaleString(),
      empty: totals.input === null,
    },
    {
      id: 'outputTokens',
      icon: 'upload',
      label: text('已报告输出 Token', 'Reported output tokens'),
      value: formatUsageNumber(totals.output),
      exact: totals.output?.toLocaleString(),
      empty: totals.output === null,
    },
    {
      id: 'cacheRate',
      icon: 'bolt',
      label: text('缓存命中率', 'Cache hit rate'),
      value: cacheRateText,
      exact: cacheRateTitle,
      empty: cacheRate === null,
      badge: ledgerUnavailable
        ? undefined
        : `${cacheSummary.comparableRecords}/${cacheSummary.totalRecords}`,
      badgeTitle: text('可比较报告 / 已保存报告', 'Comparable reports / saved reports'),
    },
    {
      id: 'duration',
      icon: 'clock',
      label: text('录音时长', 'Recording duration'),
      value: durationDisplay,
      exact:
        durationDisplay === '—' ? undefined : `${Math.round(seconds)} ${text('秒', 'seconds')}`,
      empty: durationDisplay === '—',
    },
  ];
  const stats: Array<[string, string, string?]> = metricItems.map((item) => [
    item.label,
    item.value,
    item.exact,
  ]);

  const grouped = new Map<string, number>();
  const serviceMap = new Map<
    string,
    {
      stage: string;
      stageKind: UsageStageKind;
      provider: string;
      model: string | null;
      count: number;
    }
  >();
  for (const row of rows) {
    const stages: Array<
      [string, UsageStageKind, string | null | undefined, string | null | undefined]
    > =
      row.pipelineMode === 'multimodal'
        ? [[text('多模态', 'Multimodal'), 'multimodal', row.llmProvider, row.llmModel]]
        : [
            [text('语音识别', 'ASR'), 'asr', row.asrProvider, row.asrModel],
            [
              row.translationActive
                ? text('翻译', 'Translation')
                : text('听写后处理', 'Dictation processing'),
              row.translationActive ? 'translation' : 'postprocess',
              row.llmProvider,
              row.llmModel,
            ],
          ];
    for (const [stage, stageKind, provider, model] of stages) {
      if (!provider) continue;
      const key = [stage, provider, model].filter(Boolean).join(' · ');
      grouped.set(key, (grouped.get(key) ?? 0) + 1);
      const existing = serviceMap.get(key);
      if (existing) {
        existing.count += 1;
      } else {
        serviceMap.set(key, {
          stage,
          stageKind,
          provider,
          model: model || null,
          count: 1,
        });
      }
    }
  }
  const totalServiceCalls = [...serviceMap.values()].reduce((sum, item) => sum + item.count, 0);
  const serviceItems: UsageServiceItem[] = [...serviceMap.entries()]
    .map(([key, item]) => ({
      key,
      ...item,
      share: totalServiceCalls > 0 ? item.count / totalServiceCalls : 0,
    }))
    .sort((a, b) => b.count - a.count || a.key.localeCompare(b.key));

  // Single-pass O(days + rows) daily bucketing keyed by local calendar date so
  // DST transitions (23h / 25h local days) match local-midnight intervals exactly.
  const localDayKey = (d: Date) => d.getFullYear() * 10_000 + d.getMonth() * 100 + d.getDate();
  const dailyBuckets = Array.from({ length: days }, (_, index) => {
    const date = new Date(now);
    date.setHours(0, 0, 0, 0);
    date.setDate(date.getDate() - (days - index - 1));
    return { date, key: localDayKey(date), count: 0 };
  });
  if (dailyBuckets.length > 0) {
    const windowStart = dailyBuckets[0].date.getTime();
    const windowEndDate = new Date(dailyBuckets[dailyBuckets.length - 1].date);
    windowEndDate.setDate(windowEndDate.getDate() + 1);
    const windowEnd = windowEndDate.getTime();
    const bucketByKey = new Map<number, (typeof dailyBuckets)[number]>();
    for (const bucket of dailyBuckets) {
      bucketByKey.set(bucket.key, bucket);
    }
    for (const row of rows) {
      const created = new Date(row.createdAt);
      const time = created.getTime();
      if (time >= windowStart && time < windowEnd) {
        const bucket = bucketByKey.get(localDayKey(created));
        if (bucket) bucket.count += 1;
      }
    }
  }
  const daily = dailyBuckets.map(({ date, count }) => ({ date, count }));
  const totalDaily = daily.reduce((sum, day) => sum + day.count, 0);
  const maxDaily = Math.max(1, ...daily.map((day) => day.count));

  return {
    days,
    stats,
    metricItems,
    cacheSummary,
    cacheGroups,
    cachePercent,
    grouped,
    serviceItems,
    totalServiceCalls,
    daily,
    totalDaily,
    maxDaily,
    modelPurposes: summarizeModelUsageByPurpose(reported),
    historyUnavailable,
    ledgerUnavailable,
    rows: reportedRows,
  };
}
