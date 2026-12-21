import type { Channel, ChannelKind, ProviderDescriptor } from '../../api/providers';

type Approval = Pick<Channel, 'id' | 'providerType'>;

/**
 * On-device ASR engines that can take part in a backup chain in either
 * direction: a cloud primary may fall back to them, and they may fall back to
 * an approved cloud channel. Mirrors LOCAL_BACKUP_ASR_PROVIDER_TYPES in
 * openless-core's channel_failover.rs; experimental engines stay out.
 */
export const LOCAL_BACKUP_ASR_PROVIDERS = new Set([
  'local-qwen3',
  'local-qwen3-mlx',
  'local-qwen3-c',
  'local-whisper',
  'foundry-local-whisper',
  'sherpa-onnx-local',
]);

export function backupChoices(
  kind: ChannelKind,
  channels: Channel[],
  activeId: string | null,
  descriptors: ProviderDescriptor[],
  approvals: Approval[],
) {
  const primary = channels.find((c) => c.id === activeId);
  const supported = (c: Channel) =>
    descriptors.some(
      (d) =>
        d.providerType === c.providerType &&
        (kind === 'llm' ||
          d.authRequirement !== 'none' ||
          LOCAL_BACKUP_ASR_PROVIDERS.has(c.providerType)),
    );
  if (!primary?.enabled || !supported(primary) || primary.providerType === 'lmstudio') return [];
  return channels
    .filter((c) => c.enabled && c.id !== activeId && supported(c))
    .map((c) => ({
      ...c,
      approved: approvals.some((a) => c.id === a.id && c.providerType === a.providerType),
    }));
}

export function approveBackup(current: Approval[], channel: Approval, enable: boolean): Approval[] {
  const rest = current.filter((a) => a.id !== channel.id);
  return enable ? [...rest, { id: channel.id, providerType: channel.providerType }] : rest;
}
