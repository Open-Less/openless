import { useTranslation } from 'react-i18next';
import { PercentLoader } from '../ui/feedback/PercentLoader';
import { Button } from '../ui/controls/Button';
import { HeadingText } from '../ui/layout/HeadingText';

export function CoreStartupScreen({
  error,
  compact = false,
}: {
  error?: string | null;
  compact?: boolean;
}) {
  const { t } = useTranslation();
  return (
    <div className="ol-startup" data-compact={compact || undefined}>
      <div className="ol-startup-content" role={error ? 'alert' : 'status'} aria-busy={!error}>
        {!error && (
          <div style={{ marginBottom: compact ? 6 : 16 }}>
            <PercentLoader size={compact ? 28 : 48} />
          </div>
        )}
        <strong className="ol-card-title">
          {error ? <HeadingText>{t('startup.failed')}</HeadingText> : 'OpenLess'}
        </strong>
        <p>{t(error ? 'startup.recovery' : 'startup.loading')}</p>
        {error && !compact && (
          <>
            <Button
              variant="primary"
              className="ol-startup-retry"
              onClick={() => window.location.reload()}
            >
              {t('startup.retry')}
            </Button>
            <details>
              <summary>{t('startup.details')}</summary>
              <pre>{error}</pre>
            </details>
          </>
        )}
      </div>
    </div>
  );
}
