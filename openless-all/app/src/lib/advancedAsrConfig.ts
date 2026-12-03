// Advanced ASR config JSON matching backend coordinator.rs::AdvancedAsrConfig.

export interface AdvancedAsrConfig {
  verboseJson: boolean;
  chunkDurationMs: number | null;
  enableItn: boolean;
}

export function parseAdvancedAsrConfig(raw: string | null): AdvancedAsrConfig {
  if (!raw) {
    return { verboseJson: false, chunkDurationMs: null, enableItn: true };
  }
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return { verboseJson: false, chunkDurationMs: null, enableItn: true };
  }
  if (typeof value !== 'object' || value === null) {
    return { verboseJson: false, chunkDurationMs: null, enableItn: true };
  }
  const record = value as Record<string, unknown>;
  const rawMs = record.chunkDurationMs;
  const chunkDurationMs =
    typeof rawMs === 'number' && Number.isFinite(rawMs) && rawMs > 0 ? Math.floor(rawMs) : null;
  return {
    verboseJson: record.verboseJson === true,
    chunkDurationMs,
    enableItn: record.enableItn !== false,
  };
}

export function serializeAdvancedAsrConfig(config: AdvancedAsrConfig): string {
  return JSON.stringify({
    verboseJson: config.verboseJson,
    chunkDurationMs: config.chunkDurationMs,
    enableItn: config.enableItn,
  });
}
