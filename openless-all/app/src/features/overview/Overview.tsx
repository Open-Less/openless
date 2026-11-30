import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ActivityDay, DictationSession } from '../../api/contracts';
import type { ProviderKind } from '../../api/providers';
import type { OverviewSettingsSection } from '../../lib/overviewSetup';
import { historyStore, useActivityStats, useHistoryRecords } from '../../data/history';
import { useHotkeySettings } from '../../data/preferences';
import { getRuntimeEnvironment, getShortcutPlatform } from '../../runtime/environment';
import {
  buildPeriodSeries,
  type ActivityPeriod,
  type ActivityMetric,
} from '../../lib/activityMetrics';
import { HarmonyDictation } from '../dictation/HarmonyDictation';
import { useMobileLayout } from '../../lib/useMobileLayout';
import { PageHeader } from '../../ui/layout/PageHeader';
import { Button } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { REOPEN_ONBOARDING_EVENT } from '../../lib/desktopOnboarding';
import { useModalActive } from '../../ui/layout/AppViewport';
import { useInteraction } from '../../ui/overlays/InteractionProvider';
import { PeriodMetricsCard } from './PeriodMetricsCard';
import { ActivityHeatmap } from './ActivityHeatmap';
import { TodayMetrics } from './TodayMetrics';
import { RecentHistory } from './RecentHistory';
import { OverviewServiceStatus, useOverviewServices } from './ServiceStatus';
import './overview.css';

interface OverviewProps {
  onOpenHistory?: () => void;
  onOpenSettings?: (section: OverviewSettingsSection, serviceView?: ProviderKind) => void;
}

const emptyHistory: DictationSession[] = [];
const emptyActivity: ActivityDay[] = [];

export function Overview({ onOpenHistory, onOpenSettings }: OverviewProps) {
  const { t } = useTranslation();
  const { notify } = useInteraction('overview');
  const modalActive = useModalActive();
  const { prefs } = useHotkeySettings();
  const runtime = getRuntimeEnvironment();
  const mobile = useMobileLayout();
  const { isMac } = getShortcutPlatform();
  const history = useHistoryRecords();
  const activity = useActivityStats();
  const services = useOverviewServices();
  const refreshing = useRef(false);
  const [period, setPeriod] = useState<ActivityPeriod>(7);
  const [metric, setMetric] = useState<ActivityMetric>('count');
  const series = useMemo(
    () => buildPeriodSeries(activity.data ?? [], period, metric),
    [activity.data, period, metric],
  );
  const refreshServices = services.refresh;

  const refreshAll = useCallback(async () => {
    if (refreshing.current) return;
    refreshing.current = true;
    try {
      const [snapshots, credentials] = await Promise.all([
        historyStore.refresh(),
        refreshServices(),
      ]);
      if (credentials === 'stale') return;
      const ok = credentials === 'ok' && snapshots.every((snapshot) => snapshot.error === null);
      notify(
        ok
          ? { message: t('common.refreshed'), state: 'saved' }
          : { message: t('common.operationFailed'), state: 'failed', durationMs: 3500 },
      );
    } finally {
      refreshing.current = false;
    }
  }, [notify, refreshServices, t]);

  useEffect(() => {
    if (modalActive) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat || event.altKey || event.shiftKey) return;
      if ((isMac ? event.metaKey : event.ctrlKey) && event.key.toLowerCase() === 'r') {
        event.preventDefault();
        void refreshAll();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isMac, modalActive, refreshAll]);

  return (
    <div
      className="ol-overview-dashboard"
      data-mobile={mobile || undefined}
      data-ol-overview-pending={
        (history.data === null && history.error === null) ||
        (activity.data === null && activity.error === null) ||
        undefined
      }
    >
      <PageHeader
        compact
        title={t('overview.title')}
        titleRight={!runtime.isMobile && (
          <Button variant="ghost" size="sm"
            onClick={() => window.dispatchEvent(new Event(REOPEN_ONBOARDING_EVENT))}>
            {t('desktopGuide.reopen')}
          </Button>
        )}
        right={
          services.setup.providers.length > 0 ? (
            <OverviewServiceStatus services={services} onOpenSettings={onOpenSettings} />
          ) : services.loading ? (
            <div role="status" className="ol-overview-service-status">
              {t('overview.statusLoading')}
            </div>
          ) : (
            <EmptyState
              size="row"
              kind="failed"
              title={t('emptyStates.failed.overviewServiceTitle')}
              primaryAction={{
                label: t('emptyStates.tryAgain'),
                onClick: () => void services.refresh(),
                retry: true,
                loading: services.loading,
              }}
              style={{ width: 'auto', padding: '4px 10px', minHeight: 30 }}
            />
          )
        }
      />
      {runtime.host === 'harmony' && <HarmonyDictation onComplete={historyStore.invalidate} />}
      <TodayMetrics
        mobile={mobile}
        history={history.data ?? emptyHistory}
        historyError={history.error !== null && history.data === null}
      />
      <section
        className="ol-grid-12 ol-grid-fill ol-overview-lower"
        data-columns={mobile ? '1' : undefined}
      >
        <PeriodMetricsCard
          series={series}
          period={period}
          metric={metric}
          onPeriodChange={setPeriod}
          onMetricChange={setMetric}
          loadError={activity.error !== null && activity.data === null}
          retrying={activity.loading}
          onRetry={() => void historyStore.refreshActivity()}
        />
        <RecentHistory
          history={history.data ?? emptyHistory}
          historyError={history.error !== null}
          loading={history.data === null && history.loading}
          retrying={history.loading}
          onOpenHistory={onOpenHistory}
          onOpenShortcuts={onOpenSettings ? () => onOpenSettings('shortcuts') : undefined}
          onRetry={() => void historyStore.refreshRecords()}
        />
      </section>
      {!runtime.isMobile &&
        prefs?.showOverviewActivityHeatmap !== false &&
        (activity.error && !activity.data ? (
          <EmptyState
            size="card"
            kind="failed"
            icon="circle-alert"
            title={t('emptyStates.failed.overviewHeatmapTitle')}
            primaryAction={{
              label: t('emptyStates.tryAgain'),
              onClick: () => void historyStore.refreshActivity(),
              retry: true,
              loading: activity.loading,
            }}
          />
        ) : (
          <ActivityHeatmap
            activity={activity.data ?? emptyActivity}
            pending={activity.data === null}
            mobile={mobile}
          />
        ))}
    </div>
  );
}
