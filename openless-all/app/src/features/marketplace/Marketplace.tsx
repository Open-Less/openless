import { TextField } from '../../ui/controls/TextField';
import { HeadingText } from '../../ui/layout/HeadingText';
import { AnimatePresence, motion } from 'framer-motion';
import { useReducedMotion, type MotionPoint } from '../../lib/motion';
import { staggerDelaySec } from '../../lib/motionStagger';
import { motionCurve, motionDuration } from '../../lib/motionTiming';
import { effectiveSpeed, scaledDuration, useMotionTokens } from '../../lib/motionTokens';
import { useId, useState } from 'react';
import { ExpandingSearch } from '../../components/ExpandingSearch';
import { GithubLoginModal } from '../../components/GithubLoginModal';
import { Icon } from '../../components/Icon';
import { LikeButton } from './LikeButton';
import { ThinkingDots } from '../../components/ThinkingDots';
import { ExitPresence, PresenceModal } from '../../components/ui/Modal';
import {
  canStartMarketplaceInstall,
  isMarketplaceInstallActive,
  isMarketplaceInstallErrorForPack,
} from '../../lib/marketplaceInstall';
import { Button as Btn } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { PageHeader } from '../../ui/layout/PageHeader';
import { Pill } from '../../ui/controls/Pill';
import { useMarketplaceWorkspace } from './useMarketplaceWorkspace';
import './marketplace.css';

export function Marketplace() {
  const reducedMotion = useReducedMotion();
  const motionTokens = useMotionTokens();
  const [detailOrigin, setDetailOrigin] = useState<MotionPoint | null>(null);
  const uploadTitleId = useId();
  const {
    t,
    mobile,
    stackLayout,
    prefs,
    items,
    loading,
    loadError,
    query,
    setQuery,
    sort,
    setSort,
    selectedId,
    closeDetail,
    detail,
    detailLoading,
    detailError,
    installingPackId,
    downloadingPackId,
    installError,
    showUpload,
    uploading,
    setShowUpload,
    uploadOriginPackId,
    setUploadOriginPackId,
    uploadTargetName,
    setUploadTargetName,
    localPacks,
    selectedUploadPackId,
    setSelectedUploadPackId,
    myPacks,
    showMyPacks,
    setShowMyPacks,
    myPacksQuery,
    setMyPacksQuery,
    myPacksLoading,
    myPacksError,
    showLogin,
    setShowLogin,
    likedIds,
    likesSettled,
    currentLogin,
    marketplaceSignedIn,
    authorizedLogin,
    canUpload,
    isDerivative,
    refresh,
    visibleItems,
    visibleMyPacks,
    refreshMyPacks,
    openDetail,
    onInstall,
    onDownload,
    onLike,
    openUploadPicker,
    onDelete,
    onDeleteMine,
    onUpload,
    onLoginSuccess,
    sortPills,
  } = useMarketplaceWorkspace();
  return (
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        height: '100%',
        minHeight: 0,
        position: 'relative',
      }}
    >
      <PageHeader
        kicker={t('marketplace.kicker')}
        title={t('marketplace.title')}
        desc={t('marketplace.desc')}
        right={
          <div
            style={{
              display: 'flex',
              gap: 8,
              alignItems: 'center',
              flexWrap: 'wrap',
              justifyContent: 'flex-end',
            }}
          >
            <Btn
              variant="secondary"
              size="sm"
              onClick={() => setShowMyPacks(true)}
              title={
                authorizedLogin
                  ? t('marketplace.myPacks.buttonTitle', { login: authorizedLogin })
                  : t('marketplace.myPacks.buttonTitleEmpty')
              }
            >
              <span
                style={{
                  width: 18,
                  height: 18,
                  borderRadius: 'var(--ol-radius)',
                  display: 'inline-grid',
                  placeItems: 'center',
                  background: 'var(--ol-surface-2)',
                  fontSize: 10,
                  fontWeight: 'calc(750 + var(--ol-font-weight-offset))',
                }}
              >
                {(authorizedLogin || '?').slice(0, 1).toUpperCase()}
              </span>
              <span>{t('marketplace.myPacks.buttonLabel')}</span>
            </Btn>
          </div>
        }
      />

      {/* Sort stays put; search is the dictionary's circular control, expanding left. */}
      <div
        className="ol-flex-row"
        style={{
          display: 'flex',
          gap: 10,
          alignItems: stackLayout ? 'stretch' : 'center',
          flexDirection: stackLayout ? 'column' : 'row',
          justifyContent: 'space-between',
          padding: '4px 0 14px',
        }}
      >
        <div
          className="ol-flex-row ol-flex-split"
          style={{ display: 'flex', gap: 4, flexWrap: 'wrap' }}
        >
          {sortPills.map((p) => (
            <button
              key={p.id}
              onClick={() => setSort(p.id)}
              style={{
                padding: '6px 10px',
                fontSize: 12,
                border: '0.5px solid var(--ol-line-strong)',
                borderRadius: 'var(--ol-control-radius)',
                cursor: 'pointer',
                background: sort === p.id ? 'var(--ol-blue-soft)' : 'var(--ol-surface)',
                color: sort === p.id ? 'var(--ol-blue)' : 'var(--ol-ink-2)',
              }}
            >
              {p.label}
            </button>
          ))}
        </div>
        <ExpandingSearch
          value={query}
          onChange={setQuery}
          placeholder={t('marketplace.searchPlaceholder')}
          label={t('marketplace.searchPlaceholder')}
        />
      </div>

      {loadError && visibleItems.length > 0 && (() => {
        const friendly = toUserFacingError(loadError, 'marketplace');
        return (
          <div style={{ marginBottom: 12 }}>
            <EmptyState
              size="card"
              kind="failed"
              icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
              title={friendly.title}
              details={friendly.details}
              primaryAction={{
                label: t('emptyStates.tryAgain'),
                onClick: () => void refresh(),
                retry: true,
                loading,
              }}
            />
          </div>
        );
      })()}

      {/* Card list / my packs */}
      <div style={{ flex: 1, overflow: 'auto' }} className="ol-thinscroll ol-scroll-fade">
        {(loading && items.length === 0) || (sort === 'liked' && !likesSettled) ? (
          <div
            className="ol-grid-auto-cards ol-grid-12 ol-grid-cards"
            data-columns={stackLayout ? '1' : undefined}
            role="status"
            aria-busy="true"
            aria-label={t('common.loading')}
          >
            {Array.from({ length: 6 }, (_, index) => (
              <div
                key={index}
                className="ol-skeleton"
                aria-hidden="true"
                style={{ minHeight: 148, borderRadius: 'var(--ol-r-lg)' }}
              />
            ))}
          </div>
        ) : loadError && visibleItems.length === 0 ? (
          (() => {
            const friendly = toUserFacingError(loadError, 'marketplace');
            return (
              <EmptyState
                size="page"
                kind="failed"
                icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
                title={friendly.title}
                description={friendly.description}
                details={friendly.details}
                primaryAction={{
                  label: t('emptyStates.tryAgain'),
                  onClick: () => void refresh(),
                  retry: true,
                  loading,
                }}
              />
            );
          })()
        ) : visibleItems.length === 0 ? (
          query.trim() ? (
            <EmptyState
              size="page"
              kind="no-results"
              wireframe="no-results"
              title={t('emptyStates.noResults.marketplaceTitle', { query: query.trim() })}
              description={t('emptyStates.noResults.marketplaceDesc')}
              primaryAction={{
                label: t('emptyStates.clearSearch'),
                onClick: () => setQuery(''),
              }}
            />
          ) : sort === 'liked' ? (
            <EmptyState
              size="page"
              kind="first-use"
              icon="heart"
              title={t('emptyStates.firstUse.marketplaceLikedTitle')}
              description={t('emptyStates.firstUse.marketplaceLikedDesc')}
              primaryAction={{
                label: t('emptyStates.firstUse.marketplaceBrowsePopular'),
                onClick: () => setSort('popular'),
              }}
            />
          ) : (
            <EmptyState
              size="page"
              kind="first-use"
              icon="sparkles"
              title={t('emptyStates.firstUse.marketplaceCatalogTitle')}
              description={t('emptyStates.firstUse.marketplaceCatalogDesc')}
              primaryAction={{
                label: t('emptyStates.tryAgain'),
                onClick: () => void refresh(),
                retry: true,
                loading,
                variant: 'secondary',
              }}
            />
          )
        ) : (
          <div
            className="ol-grid-auto-cards ol-grid-12 ol-grid-cards"
            data-columns={stackLayout ? '1' : undefined}
          >
            <AnimatePresence mode="sync">
              {visibleItems.map((p, index) => {
                const isDownloading = downloadingPackId === p.id;
                const enterDuration = reducedMotion
                  ? motionDuration.reduced / 1000
                  : scaledDuration(motionTokens.list.durationMs, 'list', motionTokens) / 1000;
                const exitDuration = reducedMotion
                  ? motionDuration.reduced / 1000
                  : scaledDuration(motionTokens.list.exitMs, 'list', motionTokens) / 1000;
                const delay = staggerDelaySec(
                  index,
                  motionTokens.list.staggerMs,
                  motionTokens.list.staggerCap,
                  effectiveSpeed('list', motionTokens),
                  reducedMotion,
                );
                return (
                  <motion.article
                    layout={reducedMotion ? false : 'position'}
                    initial={{ opacity: 0, y: reducedMotion ? 0 : motionTokens.list.offset }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{
                      opacity: 0,
                      transition: { duration: exitDuration, ease: motionCurve.in },
                    }}
                    transition={{
                      opacity: { duration: Math.min(enterDuration, enterDuration * 0.65), delay, ease: motionCurve.out },
                      y: { duration: enterDuration, delay, ease: motionCurve.out },
                      layout: { duration: scaledDuration(motionTokens.list.collapseMs, 'list', motionTokens) / 1000, ease: motionCurve.move },
                    }}
                    key={p.id}
                    className="ol-marketplace-card"
                  >
                    <button
                      type="button"
                      className="ol-marketplace-card-trigger"
                      onClick={(event) => {
                        if (event.clientX || event.clientY) {
                          setDetailOrigin({ x: event.clientX, y: event.clientY });
                        } else {
                          const rect = event.currentTarget.getBoundingClientRect();
                          setDetailOrigin({ x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 });
                        }
                        void openDetail(p.id);
                      }}
                    >
                      <div
                        style={{
                          display: 'flex',
                          alignItems: 'baseline',
                          justifyContent: 'space-between',
                          gap: 6,
                        }}
                      >
                        <span
                          className="ol-text-heading"
                          style={{
                            fontSize: 14,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          <HeadingText>{p.name}</HeadingText>
                        </span>
                        <span
                          className="ol-text-mono"
                          style={{
                            fontSize: 10,
                            color: 'var(--ol-ink-4)',
                            fontFamily: 'var(--ol-font-mono)',
                          }}
                        >
                          v{p.version}
                        </span>
                      </div>
                      <div
                        className="ol-text-description"
                        style={{
                          fontSize: 12,
                          color: 'var(--ol-ink-3)',
                          lineHeight: 1.5,
                          display: '-webkit-box',
                          WebkitLineClamp: 2,
                          WebkitBoxOrient: 'vertical',
                          overflow: 'hidden',
                          minHeight: 36,
                        }}
                      >
                        {p.description || t('marketplace.noDescription')}
                      </div>
                      <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', marginTop: 2 }}>
                        <Pill size="sm" tone="outline">
                          {p.baseMode}
                        </Pill>
                        {isDerivative(p.originAuthorLogin) && (
                          <span
                            title={t('marketplace.derivativeBadge', { login: p.originAuthorLogin })}
                          >
                            <Pill size="sm" tone="ok">
                              {t('marketplace.derivativeBadge', { login: p.originAuthorLogin })}
                            </Pill>
                          </span>
                        )}
                        {p.tags.slice(0, 2).map((tag) => (
                          <Pill key={tag} size="sm" tone="default">
                            {tag}
                          </Pill>
                        ))}
                      </div>
                    </button>
                    <div className="ol-marketplace-card-footer">
                      <span
                        style={{
                          fontWeight: 'var(--ol-font-weight-medium)',
                          color: 'var(--ol-ink-3)',
                        }}
                      >
                        @{p.authorLogin}
                      </span>
                      <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                        <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
                          <LikeButton
                            compact
                            liked={likedIds.has(p.id)}
                            count={p.likeCount}
                            label={t('marketplace.likeBtn')}
                            onClick={() => void onLike(p.id, p.likeCount)}
                          />
                          <span className="ol-text-numeric">↓ {p.downloadCount}</span>
                        </span>
                        <Btn
                          variant="secondary"
                          size="sm"
                          disabled={downloadingPackId !== null}
                          aria-label={t('marketplace.downloadAria', { name: p.name })}
                          title={t('marketplace.downloadAria', { name: p.name })}
                          onClick={() => void onDownload(p)}
                        >
                          <Icon name="download" size={12} />
                          {isDownloading
                            ? t('marketplace.downloadingZipBtn')
                            : t('marketplace.downloadZipBtn')}
                        </Btn>
                      </div>
                    </div>
                  </motion.article>
                );
              })}
            </AnimatePresence>
          </div>
        )}
      </div>

      {/* Detail dialog — 2d click-on-content preview growing from click origin */}
      <PresenceModal
        open={Boolean(selectedId)}
        motionVariant="preview"
        motionOrigin={detailOrigin}
        zIndex={mobile || stackLayout ? 70 : 50}
        onClose={closeDetail}
        render={() =>
          selectedId && (
            <>
              {detailLoading ? (
                <div
                  style={{
                    padding: 32,
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    gap: 10,
                    color: 'var(--ol-ink-4)',
                    fontSize: 13,
                  }}
                >
                  <ThinkingDots size={18} />
                  {t('common.loading')}
                </div>
              ) : !detail ? (
                (() => {
                  const friendly = toUserFacingError(detailError, 'marketplace');
                  return (
                    <EmptyState
                      size="page"
                      kind="failed"
                      icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
                      title={friendly.title}
                      description={friendly.description}
                      details={friendly.details}
                      primaryAction={{
                        label: t('emptyStates.tryAgain'),
                        onClick: () => void openDetail(selectedId),
                        retry: true,
                      }}
                    />
                  );
                })()
              ) : (
                <>
                  <div
                    style={{
                      display: 'flex',
                      alignItems: 'baseline',
                      gap: 10,
                      marginBottom: 6,
                      flexWrap: 'wrap',
                    }}
                  >
                    <h2
                      style={{
                        margin: 0,
                        fontSize: 18,
                        fontWeight: 'var(--ol-font-weight-demibold)',
                      }}
                    >
                      <HeadingText>{detail.name}</HeadingText>
                    </h2>
                    <Pill size="sm" tone="outline">
                      {detail.baseMode}
                    </Pill>
                    {isDerivative(detail.originAuthorLogin) && (
                      <span
                        title={t('marketplace.derivativeBadge', {
                          login: detail.originAuthorLogin,
                        })}
                      >
                        <Pill size="sm" tone="ok">
                          {t('marketplace.derivativeBadge', { login: detail.originAuthorLogin })}
                        </Pill>
                      </span>
                    )}
                    <span
                      style={{
                        fontSize: 11,
                        color: 'var(--ol-ink-4)',
                        fontFamily: 'var(--ol-font-mono)',
                      }}
                    >
                      v{detail.version}
                    </span>
                  </div>
                  <div className="ol-text-numeric" style={{ fontSize: 11, color: 'var(--ol-ink-4)', marginBottom: 12 }}>
                    <span
                      style={{
                        fontWeight: 'var(--ol-font-weight-medium)',
                        color: 'var(--ol-ink-3)',
                      }}
                    >
                      @{detail.authorLogin}
                    </span>
                    {' · ↓ '}
                    {detail.downloadCount}
                  </div>
                  {detail.description && (
                    <div
                      className="ol-text-description"
                      style={{
                        fontSize: 13,
                        color: 'var(--ol-ink-2)',
                        lineHeight: 1.6,
                        marginBottom: 14,
                      }}
                    >
                      {detail.description}
                    </div>
                  )}
                  <div
                    style={{
                      padding: 12,
                      border: '0.5px solid var(--ol-line)',
                      borderRadius: 'var(--ol-r-md)',
                      background: 'var(--ol-surface-2)',
                      marginBottom: 14,
                      maxHeight: 280,
                      overflow: 'auto',
                      fontSize: 12,
                      fontFamily: 'var(--ol-font-mono)',
                      whiteSpace: 'pre-wrap',
                      color: 'var(--ol-ink-2)',
                    }}
                  >
                    {detail.prompt}
                  </div>
                  {isMarketplaceInstallErrorForPack(installError, detail.id) && (
                    <div
                      role="alert"
                      style={{
                        color: '#ef4444',
                        fontSize: 12,
                        whiteSpace: 'normal',
                        overflowWrap: 'anywhere',
                        marginBottom: 10,
                      }}
                    >
                      {installError.message}
                    </div>
                  )}
                  <div
                    style={{
                      display: 'flex',
                      justifyContent: 'space-between',
                      gap: 8,
                      alignItems: 'center',
                    }}
                  >
                    <div>
                      {marketplaceSignedIn &&
                        detail.authorLogin === currentLogin &&
                        currentLogin.length > 0 && (
                          <Btn variant="ghost" size="sm" onClick={() => void onDelete()}>
                            <span style={{ color: '#ef4444', marginRight: 4 }}>🗑</span>
                            {t('marketplace.detail.withdrawBtn')}
                          </Btn>
                        )}
                    </div>
                    <div style={{ display: 'flex', gap: 8 }}>
                      <LikeButton
                        liked={likedIds.has(detail.id)}
                        count={detail.likeCount}
                        label={
                          marketplaceSignedIn
                            ? t('marketplace.likeBtn')
                            : t('marketplace.oauth.loginBtn')
                        }
                        onClick={() => void onLike(detail.id, detail.likeCount)}
                      />
                      <Btn variant="ghost" size="sm" onClick={closeDetail}>
                        {installingPackId !== null ? t('common.close') : t('common.cancel')}
                      </Btn>
                      <Btn
                        variant="blue"
                        size="sm"
                        disabled={!canStartMarketplaceInstall(installingPackId)}
                        onClick={() => void onInstall()}
                      >
                        {isMarketplaceInstallActive(installingPackId, detail.id)
                          ? t('marketplace.installingBtn')
                          : t('marketplace.installBtn')}
                      </Btn>
                    </div>
                  </div>
                </>
              )}
            </>
          )
        }
      />

      {/* Upload picker — zIndex 60 stacks it above "my packs" (zIndex 50) */}
      <PresenceModal
        open={Boolean(showUpload)}
        zIndex={mobile || stackLayout ? 70 : 60}
        cardClassName="ol-marketplace-upload-dialog"
        labelledBy={uploadTitleId}
        onClose={() => {
          if (uploading) return;
          setShowUpload(false);
          setUploadOriginPackId(null);
          setUploadTargetName(null);
          setSelectedUploadPackId(null);
        }}
        render={() =>
          showUpload && (
            <>
              <h2
                id={uploadTitleId}
                style={{
                  margin: '0 0 12px',
                  fontSize: 16,
                  fontWeight: 'var(--ol-font-weight-demibold)',
                }}
              >
                <HeadingText>{uploadOriginPackId
                  ? t('marketplace.upload.updateTitle', {
                      name: uploadTargetName ?? t('style.pack.title'),
                    })
                  : t('marketplace.uploadTitle')}</HeadingText>
              </h2>
              <div style={{ fontSize: 12, color: 'var(--ol-ink-3)', marginBottom: 12 }}>
                {uploadOriginPackId
                  ? t('marketplace.upload.updateHint')
                  : t('marketplace.uploadHint', { login: prefs?.marketplaceDevLogin ?? '' })}
              </div>
              <div className="ol-marketplace-upload-list ol-noscrollbar">
                {localPacks.length === 0 ? (
                  <EmptyState
                    size="card"
                    kind="first-use"
                    icon="folder-plus"
                    title={t('emptyStates.firstUse.uploadNoLocalTitle')}
                    primaryAction={{
                      label: t('emptyStates.firstUse.openStylePacks'),
                      onClick: () => setShowUpload(false),
                    }}
                  />
                ) : (
                  localPacks.map((p) => {
                    const recommended =
                      !!uploadTargetName &&
                      p.name.trim().toLowerCase() === uploadTargetName.trim().toLowerCase();
                    const selected = selectedUploadPackId === p.id;
                    return (
                      <button
                        key={p.id}
                        type="button"
                        className="ol-marketplace-upload-option"
                        aria-pressed={selected}
                        disabled={uploading}
                        onClick={() =>
                          setSelectedUploadPackId((prev) => (prev === p.id ? null : p.id))
                        }
                      >
                        <span className="ol-marketplace-upload-check" aria-hidden="true">
                          {selected && <Icon name="check" size={12} />}
                        </span>
                        <strong className="ol-marketplace-upload-name">
                          {p.name}
                        </strong>
                        {recommended && (
                          <Pill size="sm" tone="blue">
                            {t('marketplace.upload.recommendedBadge')}
                          </Pill>
                        )}
                      </button>
                    );
                  })
                )}
              </div>
              {/* Bottom: cancel / confirm upload (disabled when nothing selected) */}
              <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 14 }}>
                <Btn
                  variant="ghost"
                  size="sm"
                  disabled={uploading}
                  onClick={() => {
                    setShowUpload(false);
                    setUploadOriginPackId(null);
                    setUploadTargetName(null);
                    setSelectedUploadPackId(null);
                  }}
                >
                  {t('common.cancel')}
                </Btn>
                <Btn
                  variant="blue"
                  size="sm"
                  disabled={!selectedUploadPackId || uploading}
                  onClick={() => {
                    if (selectedUploadPackId) void onUpload(selectedUploadPackId);
                  }}
                >
                  {t('marketplace.upload.confirmBtn')}
                </Btn>
              </div>
            </>
          )
        }
      />

      {/* My packs · dialog form (stacked above the marketplace page) */}
      <PresenceModal
        open={Boolean(showMyPacks)}
        zIndex={mobile || stackLayout ? 70 : 50}
        onClose={() => setShowMyPacks(false)}
        render={() =>
          showMyPacks && (
            <>
              {/* Top row: search (left) + username/login (center) + close × (right) */}
              <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginBottom: 12 }}>
                <TextField
                  type="search"
                  placeholder={t('marketplace.myPacks.searchPlaceholder')}
                  aria-label={t('marketplace.myPacks.searchPlaceholder')}
                  value={myPacksQuery}
                  onChange={(e) => setMyPacksQuery(e.target.value)}
                  autoFocus
                  style={{ flex: 1 }}
                />
                {/* Username + login chip. Click → GitHub OAuth Device Flow.
                Clicking again while signed in restarts the flow (account switch). */}
                <Btn
                  variant="secondary"
                  size="sm"
                  title={
                    authorizedLogin
                      ? t('marketplace.oauth.reloginTooltip', { login: authorizedLogin })
                      : t('marketplace.oauth.loginTooltip')
                  }
                  onClick={() => setShowLogin(true)}
                >
                  <span
                    style={{
                      width: 18,
                      height: 18,
                      borderRadius: 'var(--ol-radius)',
                      display: 'inline-grid',
                      placeItems: 'center',
                      background: authorizedLogin ? 'rgba(37,99,235,0.14)' : 'var(--ol-surface-2)',
                      fontSize: 10,
                      fontWeight: 'calc(750 + var(--ol-font-weight-offset))',
                    }}
                  >
                    {(authorizedLogin || '?').slice(0, 1).toUpperCase()}
                  </span>
                  <span>
                    {authorizedLogin ? `@${authorizedLogin}` : t('marketplace.oauth.loginBtn')}
                  </span>
                </Btn>
                {/* Close × */}
                <Btn
                  variant="secondary"
                  size="sm"
                  iconOnly
                  aria-label={t('common.close')}
                  title={t('common.close')}
                  onClick={() => setShowMyPacks(false)}
                >
                  <Icon name="close" size={16} />
                </Btn>
              </div>

              {/* Second row: count info (left) + refresh + upload (right). Counts use visibleMyPacks (withdrawn /
              superseded already removed) so they match the cards visible in the list. */}
              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: 8,
                  marginBottom: 12,
                }}
              >
                <div className="ol-text-numeric" style={{ fontSize: 11.5, color: 'var(--ol-ink-3)' }}>
                  {(() => {
                    if (!marketplaceSignedIn) return t('marketplace.myPacks.notLoggedIn');
                    const activeCount = visibleMyPacks.length;
                    const pendingCount = visibleMyPacks.filter((p) => p.state === 'pending').length;
                    return pendingCount > 0
                      ? t('marketplace.myPacks.summaryPending', {
                          count: activeCount,
                          pending: pendingCount,
                        })
                      : t('marketplace.myPacks.summary', { count: activeCount });
                  })()}
                </div>
                <div style={{ display: 'flex', gap: 6 }}>
                  <span title={canUpload ? '' : t('marketplace.uploadDisabledHint')}>
                    <Btn
                      icon="cloud"
                      variant="blue"
                      size="sm"
                      onClick={() => void openUploadPicker()}
                      disabled={!canUpload}
                    >
                      {t('marketplace.uploadBtn')}
                    </Btn>
                  </span>
                </div>
              </div>

              {/* Pack list. Four states: loading (first fetch/retry) → error (HTTP failure + inline retry)
              → empty (no packs / no match) → list. Loading has top priority so the user knows data is being fetched;
              error gets its own block with a retry button — more reliably reachable than a toast. */}
              {(() => {
                const hasLoadedAny = visibleMyPacks.length > 0 || myPacks.length > 0;
                if (myPacksLoading && !hasLoadedAny) {
                  return (
                    <div style={{ padding: '32px 12px', textAlign: 'center' }}>
                      <div style={{ fontSize: 13, color: 'var(--ol-ink-3)', marginBottom: 6 }}>
                        {t('marketplace.myPacks.loadingTitle')}
                      </div>
                      <div style={{ fontSize: 11, color: 'var(--ol-ink-4)' }}>
                        {t('marketplace.myPacks.loadingHint')}
                      </div>
                    </div>
                  );
                }
                if (myPacksError && !hasLoadedAny) {
                  const friendly = toUserFacingError(myPacksError, 'marketplace');
                  return (
                    <EmptyState
                      size="page"
                      kind="failed"
                      icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
                      title={friendly.title}
                      description={friendly.description}
                      details={friendly.details}
                      primaryAction={{
                        label: t('emptyStates.tryAgain'),
                        onClick: () => void refreshMyPacks(),
                        retry: true,
                        loading: myPacksLoading,
                      }}
                    />
                  );
                }
                if (visibleMyPacks.length === 0) {
                  if (!marketplaceSignedIn) {
                    return (
                      <EmptyState
                        size="page"
                        kind="no-access"
                        wireframe="locked-packs"
                        title={t('emptyStates.noAccess.myPacksTitle')}
                        description={t('emptyStates.noAccess.myPacksDesc')}
                        primaryAction={{
                          label: t('emptyStates.noAccess.signInGithub'),
                          onClick: () => setShowLogin(true),
                        }}
                        secondaryAction={{
                          label: t('emptyStates.noAccess.backToMarketplace'),
                          onClick: () => setShowMyPacks(false),
                        }}
                      />
                    );
                  }
                  if (myPacks.length === 0) {
                    return (
                      <EmptyState
                        size="page"
                        kind="first-use"
                        icon="cloud-upload"
                        title={t('emptyStates.firstUse.myPacksTitle')}
                        description={t('emptyStates.firstUse.myPacksDesc')}
                        primaryAction={{
                          label: t('emptyStates.firstUse.myPacksUpload'),
                          onClick: () => {
                            setShowMyPacks(false);
                            void openUploadPicker();
                          },
                        }}
                      />
                    );
                  }
                  return (
                    <EmptyState
                      size="page"
                      kind="no-results"
                      wireframe="no-results"
                      title={t('emptyStates.noResults.marketplaceTitle', {
                        query: myPacksQuery.trim(),
                      })}
                      description={t('emptyStates.noResults.marketplaceDesc')}
                      primaryAction={{
                        label: t('emptyStates.clearSearch'),
                        onClick: () => setMyPacksQuery(''),
                      }}
                    />
                  );
                }
                return null;
              })()}
              {visibleMyPacks.length > 0 && (
                <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                  {visibleMyPacks.map((pack) => (
                    <div
                      key={pack.id}
                      style={{
                        padding: 14,
                        borderRadius: 'var(--ol-r-lg)',
                        border: '0.5px solid var(--ol-line-strong)',
                        background: 'var(--ol-surface)',
                        display: 'flex',
                        flexDirection: 'column',
                        gap: 8,
                      }}
                    >
                      <div
                        style={{
                          display: 'flex',
                          justifyContent: 'space-between',
                          alignItems: 'flex-start',
                          gap: 8,
                        }}
                      >
                        <div style={{ minWidth: 0 }}>
                          <div
                            style={{
                              fontSize: 14,
                              fontWeight: 'var(--ol-font-weight-demibold)',
                              color: 'var(--ol-ink)',
                              overflow: 'hidden',
                              textOverflow: 'ellipsis',
                              whiteSpace: 'nowrap',
                            }}
                          >
                            {pack.name}
                          </div>
                          <div className="ol-text-numeric" style={{ fontSize: 11, color: 'var(--ol-ink-4)', marginTop: 3 }}>
                            v{pack.version} · {new Date(pack.updatedAt).toLocaleDateString()}
                          </div>
                        </div>
                        <Pill
                          size="sm"
                          tone={pack.state === 'approved' ? 'ok' : 'outline'}
                          style={
                            pack.state === 'rejected' || pack.state === 'withdrawn'
                              ? { color: '#ef4444', borderColor: 'rgba(239,68,68,0.28)' }
                              : undefined
                          }
                        >
                          {statusLabel(pack.state, t)}
                        </Pill>
                      </div>
                      <div style={{ display: 'flex', gap: 6, overflow: 'hidden', minHeight: 22 }}>
                        <Pill size="sm" tone="outline">
                          {pack.baseMode}
                        </Pill>
                        {pack.tags.slice(0, 3).map((tag) => (
                          <Pill key={tag} size="sm" tone="default">
                            {tag}
                          </Pill>
                        ))}
                      </div>
                      <div
                        style={{
                          display: 'flex',
                          justifyContent: 'space-between',
                          alignItems: 'center',
                          gap: 8,
                          marginTop: 2,
                        }}
                      >
                        <span className="ol-text-numeric" style={{ fontSize: 11, color: 'var(--ol-ink-4)' }}>
                          ★ {pack.likeCount} · ↓ {pack.downloadCount}
                        </span>
                        <div style={{ display: 'flex', gap: 6 }}>
                          <Btn
                            variant="ghost"
                            size="sm"
                            onClick={() => void openUploadPicker(pack.id, pack.name)}
                            disabled={!canUpload}
                          >
                            {t('marketplace.myPacks.actions.update')}
                          </Btn>
                          {pack.state !== 'withdrawn' && (
                            <Btn variant="ghost" size="sm" onClick={() => void onDeleteMine(pack)}>
                              <span style={{ color: '#ef4444' }}>
                                {t('marketplace.myPacks.actions.withdraw')}
                              </span>
                            </Btn>
                          )}
                        </div>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </>
          )
        }
      />

      {/* GitHub login dialog */}
      <ExitPresence
        open={showLogin}
        render={(closing) => (
          <GithubLoginModal
            closing={closing}
            onClose={() => setShowLogin(false)}
            onSuccess={onLoginSuccess}
          />
        )}
      />
    </div>
  );
}

function statusLabel(state: string, t: (key: string) => string): string {
  switch (state) {
    case 'pending':
      return t('marketplace.state.pending');
    case 'approved':
      return t('marketplace.state.approved');
    case 'rejected':
      return t('marketplace.state.rejected');
    case 'withdrawn':
      return t('marketplace.state.withdrawn');
    case 'superseded':
      return t('marketplace.state.superseded');
    default:
      return state || t('marketplace.state.unknown');
  }
}
