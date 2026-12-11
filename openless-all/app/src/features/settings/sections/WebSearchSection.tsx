import { TextField } from '../../../ui/controls/TextField';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { readCredential, setCredential } from '../../../api/providers';
import { Button as Btn } from '../../../ui/controls/Button';
import { EmptyState } from '../../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../../lib/userFacingError';
import { Card } from '../../../ui/layout/Card';
import { SelectLite } from '../../../ui/controls/SelectLite';
import { SettingRow } from '../../../ui/controls/SettingRow';
import { useInteraction } from '../../../ui/overlays/InteractionProvider';
import { parseSearchConfig, selectSearchProvider, type WebSearchConfig } from './webSearchConfig';
import './web-search.css';

function isInteractive(element: HTMLElement | null) {
  return element?.isConnected && !element.closest('[inert]');
}

export { defaultSearchConfig } from './webSearchConfig';
export type { WebSearchConfig } from './webSearchConfig';
export async function loadSearchConfig(): Promise<WebSearchConfig> {
  return parseSearchConfig(await readCredential('web_search.config'));
}

export function saveSearchConfig(value: WebSearchConfig): Promise<void> {
  return setCredential('web_search.config', JSON.stringify(value));
}
export function WebSearchSection() {
  const { t, i18n } = useTranslation();
  const text = (zh: string, en: string) => (i18n.language.startsWith('zh') ? zh : en);
  const heading = useRef<HTMLHeadingElement>(null);
  const { notify } = useInteraction();
  const [config, setConfig] = useState<WebSearchConfig | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const alive = useRef(false);

  const reloadConfig = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const value = await loadSearchConfig();
      if (alive.current) setConfig(value);
    } catch (err) {
      if (!alive.current) return;
      setLoadError(err instanceof Error ? err.message : String(err));
      const announce = () => {
        if (!isInteractive(heading.current)) return false;
        notify({
          state: 'failed',
          message: t('emptyStates.failed.settingsTitle'),
        });
        return true;
      };
      announce();
    } finally {
      if (alive.current) setLoading(false);
    }
  }, [notify, t]);

  useEffect(() => {
    alive.current = true;
    void reloadConfig();
    return () => {
      alive.current = false;
    };
  }, [reloadConfig]);
  return (
    <Card className="ol-web-search-settings">
      <h3 ref={heading}>Web Search</h3>
      <p>
        {text(
          '为提问提供联网搜索。免费聚合使用 FreeSerp 与 Keenable，受来源限额约束；搜索服务接收搜索词与 IP。',
          'Search questions using FreeSerp and Keenable within their free limits. Providers receive queries and your IP.',
        )}
      </p>
      {!config && loading && (
        <div
          role="status"
          aria-busy="true"
          aria-label={t('common.loading')}
          style={{ display: 'flex', flexDirection: 'column', gap: 10, marginTop: 10 }}
        >
          <div className="ol-skeleton" aria-hidden="true" style={{ height: 42, borderRadius: 'var(--ol-control-radius)' }} />
          <div className="ol-skeleton" aria-hidden="true" style={{ height: 42, borderRadius: 'var(--ol-control-radius)' }} />
        </div>
      )}
      {!config && !loading && loadError && (() => {
        const friendly = toUserFacingError(loadError, 'settings');
        return (
          <EmptyState
            size="card"
            kind="failed"
            icon="circle-alert"
            title={friendly.title}
            details={friendly.details}
            primaryAction={{
              label: t('emptyStates.tryAgain'),
              onClick: () => void reloadConfig(),
              retry: true,
              loading,
            }}
          />
        );
      })()}
      {config && (
        <>
          <SettingRow label={text('搜索服务', 'Search provider')}>
            <SelectLite
              ariaLabel={text('搜索服务', 'Search provider')}
              popupClassName="ol-web-search-options"
              value={config.provider === 'auto' ? 'free' : config.provider}
              onChange={(provider) =>
                setConfig(selectSearchProvider(config, provider as WebSearchConfig['provider']))
              }
              options={[
                { value: 'free', label: text('免费聚合搜索', 'Free Aggregated Search') },
                {
                  value: 'hybrid',
                  label: text(
                    '免费聚合搜索 + DeepSeek Web Search',
                    'Free Aggregated Search + DeepSeek Web Search',
                  ),
                },
                { value: 'free_serp', label: 'FreeSerp' },
                { value: 'bing', label: 'Bing (RSS)' },
                { value: 'tavily', label: 'Tavily' },
                { value: 'brave', label: 'Brave Search' },
                { value: 'searxng', label: 'SearXNG' },
                { value: 'off', label: text('关闭', 'Off') },
              ]}
            />
          </SettingRow>
          {config.provider === 'hybrid' && (
            <p>
              {text(
                '使用你的 DeepSeek API Key 调用官方独立 Search API；截至 2026-11-23，每千次非空成功请求 $0.75，问答模型用量另计。失败时仍使用免费有效结果。',
                'Uses your DeepSeek API key for the official standalone Search API: $0.75 per 1,000 successful non-empty requests as of 2026-11-23. Answer model usage is separate. Free results remain available if DeepSeek fails.',
              )}{' '}
              <a
                href="https://api-docs.deepseek.com/guides/search/"
                target="_blank"
                rel="noreferrer"
              >
                {text('官方说明', 'Official details')}
              </a>
            </p>
          )}
          {['tavily', 'brave', 'hybrid'].includes(config.provider) && (
            <SettingRow label={config.provider === 'hybrid' ? 'DeepSeek API Key' : 'API Key'}>
              <TextField
                aria-label="Search API Key"
                type="password"
                autoComplete="off"
                value={config.apiKey}
                onChange={(e) => setConfig({ ...config, apiKey: e.target.value })}
              />
            </SettingRow>
          )}
          {config.provider === 'searxng' && (
            <SettingRow
              label="SearXNG URL"
              desc={text(
                '可填写允许自动查询且已启用 JSON 的公开 /search 地址，不要求自建。',
                'You can use a public /search endpoint that permits automated queries and enables JSON. Self-hosting is not required.',
              )}
            >
              <TextField
                aria-label="SearXNG URL"
                type="url"
                placeholder="https://search.example.com/search"
                value={config.endpoint}
                onChange={(e) => setConfig({ ...config, endpoint: e.target.value })}
              />
            </SettingRow>
          )}
          <Btn
            variant="primary"
            disabled={
              busy ||
              (['tavily', 'brave', 'hybrid'].includes(config.provider) && !config.apiKey.trim()) ||
              (config.provider === 'searxng' && !/^https?:\/\//.test(config.endpoint))
            }
            onClick={async () => {
              setBusy(true);
              try {
                await saveSearchConfig(config);
                if (isInteractive(heading.current))
                  notify({ state: 'saved', message: t('common.saved') });
              } catch {
                if (isInteractive(heading.current)) {
                  notify({
                    state: 'failed',
                    message: text('保存失败，请重试。', 'Could not save. Please retry.'),
                  });
                }
              } finally {
                if (heading.current) setBusy(false);
              }
            }}
          >
            {text('保存', 'Save')}
          </Btn>
        </>
      )}
    </Card>
  );
}
