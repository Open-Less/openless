// Services → extension marketplace: GitHub sign-in provides the upload/like identity.
// Browsing and installing styles happens on the "styles" page; the settings page only
// manages the sign-in identity.
//
// Sign-in uses the shared <GithubLoginModal /> (GitHub OAuth Device Flow), identical to the
// style marketplace — clicking sign-in opens the unified login window, and once authorized
// the token is kept by the Rust CredentialsVault; prefs.marketplaceDevLogin is display-only.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHotkeySettings } from '../../../data/preferences';
import { Icon } from '../../../components/Icon';
import { GithubLoginModal } from '../../accounts/GithubLoginModal';
import { ExitPresence } from '../../../components/ui/Modal';
import { Button as Btn } from '../../../ui/controls/Button';
import { EmptyState } from '../../../ui/feedback/EmptyState';
import { Card } from '../../../ui/layout/Card';
import { SettingsRowsSkeleton } from '../../../ui/feedback/LoadingSkeleton';
import { SectionTitle } from '../../../ui/layout/SectionTitle';
import { marketplaceAuthStatus, marketplaceLogout } from '../../../api/marketplace';

export function MarketplaceSection() {
  const { t } = useTranslation();
  const { prefs, updatePrefs: savePrefs } = useHotkeySettings();
  const [showLogin, setShowLogin] = useState(false);
  const [signedIn, setSignedIn] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void marketplaceAuthStatus()
      .then(async (status) => {
        if (cancelled) return;
        setSignedIn(status.signedIn);
        if (!status.signedIn && prefs?.marketplaceDevLogin.trim()) {
          await savePrefs((current) => ({ ...current, marketplaceDevLogin: '' }));
        }
      })
      .catch(() => {
        if (!cancelled) setSignedIn(false);
      });
    return () => {
      cancelled = true;
    };
  }, [prefs?.marketplaceDevLogin, savePrefs]);

  if (!prefs) {
    return (
      <Card>
        <SettingsRowsSkeleton rows={2} label={t('common.loading')} />
      </Card>
    );
  }

  const login = prefs.marketplaceDevLogin.trim();

  const signOut = () => {
    void (async () => {
      try {
        await marketplaceLogout();
        setSignedIn(false);
        await savePrefs((current) => ({ ...current, marketplaceDevLogin: '' }));
      } catch (error) {
        console.warn('[marketplace] sign out failed', error);
      }
    })();
  };

  return (
    <Card>
      <SectionTitle>{t('settings.marketplace.title')}</SectionTitle>

      {signedIn ? (
        /* ── Signed in ──────────────────────────────────────────────── */
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 12,
            padding: '12px 14px',
            borderRadius: 'var(--ol-r-md)',
            background: 'var(--ol-surface-2)',
            border: '0.5px solid var(--ol-line)',
          }}
        >
          <div
            style={{
              width: 38,
              height: 38,
              borderRadius: '999px',
              background: 'var(--ol-blue-soft)',
              border: '0.5px solid var(--ol-pill-blue-border)',
              color: 'var(--ol-blue)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              flexShrink: 0,
            }}
          >
            <Icon name="user" size={18} />
          </div>
          <div style={{ minWidth: 0, flex: 1 }}>
            <div style={{ fontSize: 11.5, color: 'var(--ol-ink-3)' }}>
              {t('settings.marketplace.github.signedIn')}
            </div>
            <div
              className="ol-text-ellipsis"
              style={{
                fontSize: 13.5,
                fontWeight: 'var(--ol-font-weight-semibold)',
                color: 'var(--ol-ink)',
                fontFamily: 'var(--ol-font-mono)',
              }}
            >
              @{login}
            </div>
          </div>
          <Btn variant="secondary" size="sm" onClick={signOut}>
            {t('settings.marketplace.github.signOut')}
          </Btn>
        </div>
      ) : (
        /* ── Not signed in ──────────────────────────────────────────── */
        <EmptyState
          size="card"
          kind="no-access"
          icon="lock"
          iconTone="neutral"
          title={t('emptyStates.noAccess.myPacksTitle')}
          primaryAction={{
            label: t('settings.marketplace.github.signIn'),
            variant: 'primary',
            onClick: () => setShowLogin(true),
          }}
        />
      )}

      <ExitPresence
        open={showLogin}
        render={(closing) => (
          <GithubLoginModal
            closing={closing}
            onClose={() => setShowLogin(false)}
            onSuccess={(nextLogin) => {
              setSignedIn(true);
              void savePrefs((current) => ({ ...current, marketplaceDevLogin: nextLogin })).catch(
                (e) => console.warn('[marketplace] save login to prefs failed', e),
              );
            }}
          />
        )}
      />
    </Card>
  );
}
