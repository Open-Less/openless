import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { debugAsrHotwords, type HotwordRequest } from '../../../api/files';
import { Button } from '../../../ui/controls/Button';
import './hotword-inspector.css';
import { SettingRow } from '../../../ui/controls/SettingRow';

export function HotwordInspector() {
  const { t } = useTranslation();
  const [active, setActive] = useState(false);
  const [failed, setFailed] = useState(false);
  const [rows, setRows] = useState<HotwordRequest[]>([]);

  useEffect(() => {
    if (!active) return;
    const id = Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) =>
      byte.toString(16).padStart(2, '0'),
    ).join('');
    let closed = false;
    let timer: number | undefined;
    const stop = () => {
      setActive(false);
      setRows([]);
    };
    const release = () => void debugAsrHotwords('stop', id).catch(() => {});
    const refresh = async (action: 'start' | 'read') => {
      try {
        const entries = await debugAsrHotwords(action, id);
        if (closed) {
          if (action === 'start') release();
          return;
        }
        if (!entries) return stop();
        setRows(entries);
        timer = window.setTimeout(() => void refresh('read'), 2000);
      } catch {
        if (closed) return;
        setFailed(true);
        stop();
      }
    };
    void refresh('start');
    const expiry = window.setTimeout(stop, 300000);
    return () => {
      closed = true;
      window.clearTimeout(expiry);
      window.clearTimeout(timer);
      release();
    };
  }, [active]);

  return (
    <>
      <SettingRow
        className="ol-hotword-toggle"
        label={t('settings.debug.hotwordLabel')}
        desc={t('settings.debug.hotwordDesc')}
        descriptionPlacement="inline"
      >
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            setFailed(false);
            setRows([]);
            setActive(!active);
          }}
        >
          {t(active ? 'settings.debug.hotwordStop' : 'settings.debug.hotwordStart')}
        </Button>
      </SettingRow>
      {failed && <div role="alert">{t('settings.debug.hotwordError')}</div>}
      {active && (
        <div className="ol-hotword-inspector">
          {!rows.length && <span role="status">{t('settings.debug.hotwordWait')}</span>}
          {rows.map((row) => (
            <details key={row.id}>
              <summary>
                {new Date(row.sentAt).toLocaleTimeString()} · {row.provider} ·{' '}
                {t('settings.debug.hotwordCandidates', { n: row.candidates })}
              </summary>
              {!row.fields.length && t('settings.debug.hotwordNone')}
              {row.fields.map((field) => (
                <div key={field.name}>
                  <code>{field.name}</code> · {field.count}
                  <div>
                    {field.words.join(' · ')}
                    {field.count > field.words.length && ' …'}
                  </div>
                </div>
              ))}
            </details>
          ))}
        </div>
      )}
    </>
  );
}
