import type { Channel, ChannelKind, ProviderDescriptor } from '../../api/providers';

type Approval = Pick<Channel, 'id' | 'providerType'>;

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
      (d) => d.providerType === c.providerType && (kind === 'llm' || d.authRequirement !== 'none'),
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
