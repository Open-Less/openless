import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  listChannels,
  listenCredentialsChanges,
  readCredential,
  setCredential,
  type Channel,
} from '../../api/providers';
import { Card } from '../../ui/layout/Card';
import { HeadingText } from '../../ui/layout/HeadingText';
import { SelectLite, type SelectOption } from '../../ui/controls/SelectLite';
import { SettingRow } from '../../ui/controls/SettingRow';
import { useInteraction } from '../../ui/overlays/InteractionProvider';
import { DEEPSEEK_SUITE_ACCOUNT } from './deepseekSuite';
import { LLM_LABELS } from './labels';
import {
  ASK_MODEL_CONFIG_ACCOUNT,
  DEEPSEEK_SUITE_ASK_ID,
  FOLLOW_POLISH_OPTION_VALUE,
  filterSupportedAskChannels,
  formatAskChannelOptionLabel,
  fromAskModelOptionValue,
  parseAskModelConfig,
  serializeAskModelConfig,
  toAskModelOptionValue,
} from './voiceQaModelConfig';

const LLM_LABEL_MAP = new Map<string, string>(LLM_LABELS.map((item) => [item.id, item.nameKey]));

interface LoadedAskModelState {
  providerId: string;
  channels: Channel[];
  modelsByChannel: Record<string, string>;
  deepseekSuiteConfigured: boolean;
}

export function VoiceQaSettingsSection() {
  const { t, i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const text = (zhText: string, enText: string) => (zh ? zhText : enText);
  const { notify } = useInteraction('voice-qa-model');

  const [state, setState] = useState<LoadedAskModelState | null>(null);
  const [busy, setBusy] = useState(false);
  const alive = useRef(false);
  const revision = useRef(0);

  const loadState = useCallback(async () => {
    const seq = ++revision.current;
    try {
      const [rawAskConfig, rawSuiteConfig, allLlmChannels] = await Promise.all([
        readCredential(ASK_MODEL_CONFIG_ACCOUNT).catch(() => null),
        readCredential(DEEPSEEK_SUITE_ACCOUNT).catch(() => null),
        listChannels('llm').catch(() => [] as Channel[]),
      ]);
      const supported = filterSupportedAskChannels(allLlmChannels);
      const modelEntries = await Promise.all(
        supported.map(async (channel) => {
          const model = await readCredential('ark.model_id', channel.id).catch(() => null);
          return [channel.id, model?.trim() ?? ''] as const;
        }),
      );
      let deepseekSuiteConfigured = false;
      if (rawSuiteConfig) {
        try {
          const parsed = JSON.parse(rawSuiteConfig) as { apiKey?: unknown };
          deepseekSuiteConfigured =
            typeof parsed.apiKey === 'string' && parsed.apiKey.trim().length > 0;
        } catch {
          deepseekSuiteConfigured = false;
        }
      }
      if (!alive.current || seq !== revision.current) return;
      setState({
        providerId: parseAskModelConfig(rawAskConfig).providerId,
        channels: supported,
        modelsByChannel: Object.fromEntries(modelEntries),
        deepseekSuiteConfigured,
      });
    } catch {
      if (!alive.current || seq !== revision.current) return;
      setState((current) =>
        current ?? {
          providerId: '',
          channels: [],
          modelsByChannel: {},
          deepseekSuiteConfigured: false,
        },
      );
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    let unlisten: (() => void) | undefined;
    void loadState();
    void listenCredentialsChanges(() => {
      void loadState();
    }).then(
      (stop) => {
        if (!alive.current) stop();
        else unlisten = stop;
      },
      () => undefined,
    );
    return () => {
      alive.current = false;
      unlisten?.();
    };
  }, [loadState]);

  const options = useMemo<SelectOption[]>(() => {
    if (!state) return [];
    const list: SelectOption[] = [
      {
        value: FOLLOW_POLISH_OPTION_VALUE,
        label: text('跟随润色模型（默认）', 'Follow polish model (Default)'),
      },
      {
        value: DEEPSEEK_SUITE_ASK_ID,
        label: state.deepseekSuiteConfigured
          ? text('DeepSeek 大统一 · deepseek-flash', 'DeepSeek suite · deepseek-flash')
          : text(
              'DeepSeek 大统一 · deepseek-flash（未配置 Key）',
              'DeepSeek suite · deepseek-flash (no key)',
            ),
      },
    ];
    for (const channel of state.channels) {
      const nameKey = LLM_LABEL_MAP.get(channel.providerType);
      const providerLabel = nameKey ? t(`settings.providers.${nameKey}`) : channel.providerType;
      list.push({
        value: channel.id,
        label: formatAskChannelOptionLabel({
          channel,
          providerLabel,
          modelId: state.modelsByChannel[channel.id],
          zh,
        }),
      });
    }
    const selectedValue = toAskModelOptionValue(state.providerId);
    if (
      selectedValue !== FOLLOW_POLISH_OPTION_VALUE &&
      !list.some((option) => option.value === selectedValue)
    ) {
      list.push({
        value: selectedValue,
        label: text(
          `已删除的渠道 (${selectedValue})`,
          `Removed channel (${selectedValue})`,
        ),
      });
    }
    return list;
  }, [state, t, zh]);

  const selectedValue = state ? toAskModelOptionValue(state.providerId) : FOLLOW_POLISH_OPTION_VALUE;

  const handleSelect = async (nextOption: string) => {
    if (!state || busy) return;
    const nextProviderId = fromAskModelOptionValue(nextOption);
    if (nextProviderId === state.providerId) return;
    const previous = state.providerId;
    setState({ ...state, providerId: nextProviderId });
    setBusy(true);
    const notice = notify({
      key: 'voice-qa-model-save',
      state: 'saving',
      message: t('common.saving'),
    });
    try {
      await setCredential(
        ASK_MODEL_CONFIG_ACCOUNT,
        serializeAskModelConfig({ providerId: nextProviderId }),
      );
      notice.update({
        state: 'saved',
        message: text('语音问答模型已保存', 'Voice Q&A model saved'),
      });
    } catch {
      if (alive.current) {
        setState((current) => (current ? { ...current, providerId: previous } : current));
      }
      notice.update({
        state: 'failed',
        message: t('common.operationFailed'),
      });
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  return (
    <Card style={{ marginTop: 14 }}>
      <h3>
        <HeadingText>
          {text('语音问答（Fn + Space）', 'Voice Q&A (Fn + Space)')}
        </HeadingText>
      </h3>
      <p style={{ marginBottom: 10 }}>
        {text(
          '按 Fn + Space 开始语音提问，说完按 Fn 或 Enter 结束并发送，查看完按 Fn 或 Esc 关闭窗口。',
          'Press Fn + Space to start asking by voice, Fn or Enter to finish and submit, and Fn or Esc to close.',
        )}
      </p>
      <SettingRow
        label={text('问答专用模型', 'Dedicated Q&A model')}
        desc={text(
          '默认跟随当前润色模型；单独指定后，仅用于 Fn + Space 问答，不影响普通语音输入与润色。',
          'Follows your active polish model by default. Selecting another channel overrides only Fn + Space Q&A without changing dictation polishing.',
        )}
      >
        <SelectLite
          ariaLabel={text('问答专用模型', 'Dedicated Q&A model')}
          value={selectedValue}
          disabled={!state || busy}
          onChange={(value) => void handleSelect(value)}
          options={options}
          style={{ minWidth: 240 }}
        />
      </SettingRow>
      {state && state.channels.length === 0 && (
        <p style={{ marginTop: 8, opacity: 0.72, fontSize: 12 }}>
          {text(
            '如需使用其他大模型回答问题，可先在上方切换到「传统模式」添加 LLM 渠道，再回来这里单独指定。',
            'To use another LLM for Q&A, switch to Traditional mode above to add an LLM channel, then pick it here.',
          )}
        </p>
      )}
    </Card>
  );
}
