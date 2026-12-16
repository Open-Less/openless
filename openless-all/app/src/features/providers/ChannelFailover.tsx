import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { Channel, ChannelKind, ProviderDescriptor } from '../../api/providers';
import { useHotkeySettings } from '../../data/preferences';
import { emitSaved } from '../../lib/savedEvent';
import { approveBackup, backupChoices } from './channelFailoverPolicy';
import { presetLabel } from './channelCatalog';

export function ChannelFailover({
  kind,
  channels,
  activeId,
  descriptors,
}: {
  kind: ChannelKind;
  channels: Channel[];
  activeId: string | null;
  descriptors: ProviderDescriptor[];
}) {
  const { t } = useTranslation();
  const { prefs, updatePrefs } = useHotkeySettings();
  const [saving, setSaving] = useState(false);
  if (
    !prefs ||
    prefs.pipelineMode === 'deepseek' ||
    (prefs.multimodalPipelineEnabled && prefs.pipelineMode === 'multimodal')
  )
    return null;

  const field = kind === 'asr' ? 'asrFailoverChannels' : 'llmFailoverChannels';
  const choices = backupChoices(kind, channels, activeId, descriptors, prefs[field] ?? []);
  if (!choices.length) return null;

  async function change(channel: Channel, checked: boolean) {
    setSaving(true);
    try {
      await updatePrefs((current) => ({
        ...current,
        [field]: approveBackup(current[field] ?? [], channel, checked),
      }));
    } catch {
      emitSaved('failed', t('common.operationFailed'));
    } finally {
      setSaving(false);
    }
  }

  return (
    <details style={{ marginTop: 12, fontSize: 13, color: 'var(--ol-ink-2)' }}>
      <summary style={{ cursor: 'pointer' }}>
        {t('settings.channels.failoverTitle', { n: choices.filter((c) => c.approved).length })}
      </summary>
      <p style={{ margin: '8px 0', fontSize: 12, lineHeight: 1.6 }}>
        {t(kind === 'asr' ? 'settings.channels.failoverAsr' : 'settings.channels.failoverLlm')}
      </p>
      {choices.map((channel) => (
        <label
          key={channel.id}
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 8,
            paddingBlock: 10,
            overflowWrap: 'anywhere',
          }}
        >
          <input
            type="checkbox"
            checked={channel.approved}
            disabled={saving}
            onChange={(e) => void change(channel, e.currentTarget.checked)}
          />
          {channels.findIndex((c) => c.id === channel.id) + 1}.{' '}
          {channel.name.trim() || presetLabel(kind, channel.providerType, t, descriptors)}
        </label>
      ))}
    </details>
  );
}
