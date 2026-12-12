// JSON config shared with Core's provider_rules.rs::AdvancedAsrConfig.

export interface AdvancedAsrConfig {
  verboseJson: boolean;
  chunkDurationMs: number | null;
  enableItn: boolean;
  enableDdc: boolean;
  enableNonstream: boolean;
}

const DEFAULT_CONFIG: AdvancedAsrConfig = {
  verboseJson: false,
  chunkDurationMs: null,
  enableItn: true,
  enableDdc: false,
  enableNonstream: false,
};

function parseConfigRecord(raw: string | null): Record<string, unknown> | null {
  if (!raw) return null;
  try {
    const value: unknown = JSON.parse(raw);
    return value && typeof value === 'object' && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}

export function parseAdvancedAsrConfig(raw: string | null): AdvancedAsrConfig {
  const record = parseConfigRecord(raw);
  if (!record) return { ...DEFAULT_CONFIG };
  const rawMs = record.chunkDurationMs;
  const chunkDurationMs =
    typeof rawMs === 'number' && Number.isFinite(rawMs) && rawMs > 0 ? Math.floor(rawMs) : null;
  return {
    verboseJson: record.verboseJson === true,
    chunkDurationMs,
    enableItn: record.enableItn !== false,
    enableDdc: record.enableDdc === true,
    enableNonstream: record.enableNonstream === true,
  };
}

export function serializeAdvancedAsrConfig(
  config: AdvancedAsrConfig,
  previousRaw: string | null = null,
): string {
  return JSON.stringify({ ...parseConfigRecord(previousRaw), ...config });
}
