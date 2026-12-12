import type { Channel } from '../../api/providers';

export const ASK_MODEL_CONFIG_ACCOUNT = 'ask_model.config';
export const DEEPSEEK_SUITE_ASK_ID = '__deepseek_suite__';
export const FOLLOW_POLISH_OPTION_VALUE = '__follow_polish__';

export const UNSUPPORTED_ASK_LLM_PROVIDER_TYPES = new Set(['codex_oauth', 'chatgpt_siwc']);

export interface AskModelConfig {
  providerId: string;
}

export const defaultAskModelConfig: AskModelConfig = {
  providerId: '',
};

export function parseAskModelConfig(raw: string | null | undefined): AskModelConfig {
  if (!raw || !raw.trim()) return { ...defaultAskModelConfig };
  try {
    const parsed = JSON.parse(raw) as Partial<AskModelConfig> | null;
    const providerId = typeof parsed?.providerId === 'string' ? parsed.providerId.trim() : '';
    return { providerId };
  } catch {
    return { ...defaultAskModelConfig };
  }
}

export function serializeAskModelConfig(config: AskModelConfig): string {
  return JSON.stringify({ providerId: config.providerId.trim() });
}

export function toAskModelOptionValue(providerId: string): string {
  const trimmed = providerId.trim();
  return trimmed ? trimmed : FOLLOW_POLISH_OPTION_VALUE;
}

export function fromAskModelOptionValue(optionValue: string): string {
  const trimmed = optionValue.trim();
  return trimmed === FOLLOW_POLISH_OPTION_VALUE ? '' : trimmed;
}

export function filterSupportedAskChannels(channels: readonly Channel[]): Channel[] {
  return channels
    .filter((channel) => !UNSUPPORTED_ASK_LLM_PROVIDER_TYPES.has(channel.providerType))
    .slice()
    .sort((a, b) => a.order - b.order);
}

export function formatAskChannelOptionLabel({
  channel,
  providerLabel,
  modelId,
  zh,
}: {
  channel: Pick<Channel, 'id' | 'name' | 'providerType' | 'enabled'>;
  providerLabel: string;
  modelId?: string | null;
  zh: boolean;
}): string {
  const baseName = channel.name.trim() || providerLabel || channel.providerType || channel.id;
  const trimmedModel = modelId?.trim();
  const base = trimmedModel ? `${baseName} · ${trimmedModel}` : baseName;
  if (!channel.enabled) {
    return zh ? `${base}（未用于润色）` : `${base} (polish off)`;
  }
  return base;
}
