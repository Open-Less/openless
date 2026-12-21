import { TextField } from '../../ui/controls/TextField';
import { AnimatePresence } from 'framer-motion';
import type { TFunction } from 'i18next';
import { memo, useCallback, useId, useRef, type CSSProperties } from 'react';
import { staggerDelaySec } from '../../lib/motionStagger';
import { motionCurve, motionDuration } from '../../lib/motionTiming';
import { effectiveSpeed, scaledDuration, useMotionTokens } from '../../lib/motionTokens';
import type { PolishMode, StylePack } from '../../api/contracts';
import { Icon } from '../../components/Icon';
import { StylePackIconPicker } from './StylePackIconPicker';
import { ExpandableText } from '../../components/ui/Disclosure';
import { DismissibleCard } from '../../components/ui/DismissibleCard';
import { PresenceModal } from '../../ui/overlays/Modal';
import { getStylePackPresentation } from '../../lib/stylePackPresentation';
import { Button as Btn } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { Card } from '../../ui/layout/Card';
import { HeadingText } from '../../ui/layout/HeadingText';
import { PageHeader } from '../../ui/layout/PageHeader';
import { Pill } from '../../ui/controls/Pill';
import { Segmented } from '../../ui/controls/Segmented';
import { useStylePackWorkspace } from './useStylePackWorkspace';
import './style-editor.css';

function modeTone(mode: PolishMode): 'default' | 'blue' | 'ok' | 'outline' | 'dark' {
  return mode === 'raw' ? 'outline' : 'default';
}

export function Style() {
  const editorTitleId = useId();
  const {
    t,
    mobile,
    reducedMotion,
    stackLayout,
    marketplacePrefs,
    canPublish,
    packs,
    setPacks,
    workflowView,
    setWorkflowView,
    draft,
    busy,
    editorOpen,
    runtimePreview,
    runtimePreviewError,
    showSaveStatus,
    rawPack,
    bodyPacks,
    selectionPolishPackId,
    dirty,
    discardDraftChanges,
    closeEditor,
    openEditorForPack,
    patchDraft,
    patchExample,
    appendExample,
    removeExample,
    handleSave,
    handleActivate,
    handleActivateSelectionStyle,
    handleResetBuiltin,
    handleDeleteImportedPack,
    handleDeleteImported,
    handleCreateFromTemplate,
    handleImportZip,
    handlePublishToMarketplace,
    handleExportZip,
  } = useStylePackWorkspace();
  const selectionPromptEditor = (
    <label style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
          flexWrap: 'wrap',
        }}
      >
        <span
          style={{
            fontSize: 12,
            fontWeight: 'var(--ol-font-weight-semibold)',
            color: 'var(--ol-ink)',
          }}
        >
          {t('style.pack.selectionPromptTitle')}
        </span>
        <Pill tone="default" size="sm">
          {t('style.pack.selectionChars', { count: draft?.selectionPrompt.length ?? 0 })}
        </Pill>
      </div>
      <span style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', lineHeight: 1.55 }}>
        {t('style.pack.selectionPromptHint')}
      </span>
      <textarea
        value={draft?.selectionPrompt ?? ''}
        onChange={(event) => patchDraft({ selectionPrompt: event.target.value })}
        style={{ ...textareaStyle, minHeight: 150 }}
      />
    </label>
  );

  const voiceEditPromptEditor = (
    <label style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
          flexWrap: 'wrap',
        }}
      >
        <span
          style={{
            fontSize: 12,
            fontWeight: 'var(--ol-font-weight-semibold)',
            color: 'var(--ol-ink)',
          }}
        >
          {t('style.pack.voiceEditPromptTitle')}
        </span>
        <Pill tone="default" size="sm">
          {t('style.pack.selectionChars', { count: draft?.voiceEditPrompt?.length ?? 0 })}
        </Pill>
      </div>
      <span style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', lineHeight: 1.55 }}>
        {t('style.pack.voiceEditPromptHint')}
      </span>
      <textarea
        value={draft?.voiceEditPrompt ?? ''}
        placeholder={t('style.pack.voiceEditPromptPlaceholder')}
        onChange={(event) => patchDraft({ voiceEditPrompt: event.target.value })}
        style={{ ...textareaStyle, minHeight: 150 }}
      />
    </label>
  );

  const selectionWorkflowEditors = (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
      {selectionPromptEditor}
      {voiceEditPromptEditor}
    </div>
  );

  const dictationPromptEditor = (
    <label style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
          flexWrap: 'wrap',
        }}
      >
        <span
          style={{
            fontSize: 12,
            fontWeight: 'var(--ol-font-weight-semibold)',
            color: 'var(--ol-ink)',
          }}
        >
          {t('style.pack.dictationPromptTitle')}
        </span>
        <Pill tone="default" size="sm">
          {t('style.pack.promptChars', { count: draft?.prompt.length ?? 0 })}
        </Pill>
      </div>
      <span style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', lineHeight: 1.55 }}>
        {t('style.pack.dictationPromptHint')}
      </span>
      <textarea
        value={draft?.prompt ?? ''}
        onChange={(event) => patchDraft({ prompt: event.target.value })}
        style={{ ...textareaStyle, minHeight: 210 }}
      />
    </label>
  );

  const packActionsRef = useRef({
    setPacks,
    showSaveStatus,
    handleActivate,
    handleActivateSelectionStyle,
    handleExportZip,
    openEditorForPack,
    handleDeleteImportedPack,
    handleCreateFromTemplate,
  });
  packActionsRef.current = {
    setPacks,
    showSaveStatus,
    handleActivate,
    handleActivateSelectionStyle,
    handleExportZip,
    openEditorForPack,
    handleDeleteImportedPack,
    handleCreateFromTemplate,
  };
  const onSavedIcon = useCallback((saved: StylePack) => {
    packActionsRef.current.setPacks((current) =>
      current.map((item) =>
        item.id === saved.id
          ? { ...item, iconPath: saved.iconPath, updatedAt: saved.updatedAt }
          : item,
      ),
    );
  }, []);
  const onIconStatus = useCallback((failed: boolean, message: string) => {
    packActionsRef.current.showSaveStatus(failed ? 'failed' : 'saved', message, true);
  }, []);
  const onActivatePack = useCallback(
    (pack: StylePack, selection: boolean) => {
      void (selection
        ? packActionsRef.current.handleActivateSelectionStyle(pack)
        : packActionsRef.current.handleActivate(pack));
    },
    [],
  );
  const onExportPack = useCallback((pack: StylePack) => {
    void packActionsRef.current.handleExportZip(pack);
  }, []);
  const onEditPack = useCallback((pack: StylePack) => {
    void packActionsRef.current.openEditorForPack(pack);
  }, []);
  const onDeletePack = useCallback((pack: StylePack) => {
    void packActionsRef.current.handleDeleteImportedPack(pack);
  }, []);
  const onCreatePack = useCallback(() => {
    void packActionsRef.current.handleCreateFromTemplate();
  }, []);

  return (
    <>
      <PageHeader
        kicker={t('style.pack.kicker')}
        title={t('style.pack.title')}
        desc={t('style.pack.desc')}
        right={
          <div
            className="ol-flex-row ol-flex-push"
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              flexWrap: 'wrap',
              justifyContent: stackLayout ? 'flex-start' : 'flex-end',
              marginTop: stackLayout ? 0 : 40,
              width: stackLayout ? '100%' : undefined,
            }}
          >
            <Btn
              variant="blue"
              icon="archive"
              onClick={() => void handleImportZip()}
              disabled={busy === 'importing'}
            >
              {busy === 'importing' ? t('common.loading') : t('style.pack.importZip')}
            </Btn>
          </div>
        }
      />

      <Card
        padding={0}
        style={{
          overflow: 'hidden',
          flex: '1 1 0',
          minHeight: 0,
          display: 'flex',
          flexDirection: 'column',
        }}
      >
        <div
          style={{
            padding: stackLayout ? 14 : 18,
            borderBottom: '0.5px solid var(--ol-line)',
            flexShrink: 0,
          }}
        >
          <div
            className="ol-flex-row"
            style={{
              display: 'flex',
              alignItems: 'flex-start',
              justifyContent: 'space-between',
              gap: 12,
              flexWrap: 'wrap',
              flexDirection: stackLayout ? 'column' : 'row',
            }}
          >
            <div
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 12,
                flexWrap: 'wrap',
                minWidth: 0,
              }}
            >
              <div>
                <div
                  style={{
                    fontSize: 15,
                    fontWeight: 'var(--ol-font-weight-semibold)',
                    color: 'var(--ol-ink)',
                  }}
                >
                  {workflowView === 'dictation'
                    ? t('style.pack.listTitle')
                    : t('style.pack.selectionListTitle')}
                </div>
                <div
                  style={{ fontSize: 12, color: 'var(--ol-ink-3)', marginTop: 4, maxWidth: 760 }}
                >
                  {workflowView === 'dictation'
                    ? t('style.pack.listDesc')
                    : t('style.pack.selectionListDesc')}
                </div>
              </div>
              {rawPack && workflowView === 'dictation' && (
                <Btn
                  variant="secondary"
                  size="sm"
                  onClick={() => void handleActivate(rawPack)}
                  disabled={rawPack.active || busy === 'activating'}
                  title={getStylePackPresentation(rawPack, t).name}
                >
                  <span>{getStylePackPresentation(rawPack, t).name}</span>
                  {rawPack.active && (
                    <span style={{ fontSize: 11, opacity: 0.85 }}>·{t('style.pack.active')}</span>
                  )}
                </Btn>
              )}
            </div>
            <div
              className="ol-flex-row ol-flex-split"
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 8,
                flexWrap: 'wrap',
                minWidth: 0,
                width: stackLayout ? '100%' : undefined,
              }}
            >
              <Segmented
                label={t('style.pack.listTitle')}
                value={workflowView}
                onChange={setWorkflowView}
                compact
                options={[
                  { value: 'dictation', label: t('style.pack.dictationTab') },
                  { value: 'selection', label: t('style.pack.selectionTab') },
                ]}
              />
              <Pill tone="outline">{t('style.pack.listCount', { count: packs.length })}</Pill>
            </div>
          </div>
        </div>
        <StylePackGrid
          bodyPacks={bodyPacks}
          loading={busy === 'loading' && bodyPacks.length === 0}
          workflowView={workflowView}
          selectionPolishPackId={selectionPolishPackId}
          marketplaceDevLogin={(marketplacePrefs?.marketplaceDevLogin ?? '').trim()}
          busy={busy}
          stackLayout={stackLayout}
          reducedMotion={Boolean(reducedMotion)}
          editorOpen={editorOpen}
          t={t}
          onSavedIcon={onSavedIcon}
          onIconStatus={onIconStatus}
          onActivatePack={onActivatePack}
          onExportPack={onExportPack}
          onEditPack={onEditPack}
          onDeletePack={onDeletePack}
          onCreatePack={onCreatePack}
        />
      </Card>

      <PresenceModal
        open={editorOpen}
        onClose={closeEditor}
        zIndex={mobile ? 70 : 40}
        motionVariant={mobile ? 'sheet' : 'side-panel'}
        overlayClassName={
          mobile
            ? 'ol-style-editor-overlay ol-style-editor-overlay--mobile'
            : 'ol-style-editor-overlay'
        }
        cardClassName="ol-style-editor-dialog"
        width={mobile ? '100%' : 'min(760px, calc(100vw - 32px))'}
        labelledBy={editorTitleId}
        style={{
          padding: 0,
          height: '100%',
          overflow: 'hidden',
          background: 'transparent',
          boxShadow: mobile ? 'none' : 'var(--ol-dialog-shadow)',
          borderRadius: mobile ? 0 : 'var(--ol-dialog-radius)',
        }}
        render={() => (
              <Card
                padding={0}
                className="ol-style-editor-card"
                data-mobile={mobile ? 'true' : undefined}
                style={{
                  boxShadow: mobile ? 'none' : 'var(--ol-dialog-shadow)',
                  borderRadius: mobile ? 0 : 'var(--ol-dialog-radius)',
                }}
              >
                <div className="ol-style-editor-header">
                  <div
                    style={{
                      display: 'flex',
                      alignItems: 'flex-start',
                      justifyContent: 'space-between',
                      gap: 12,
                    }}
                  >
                    <div style={{ minWidth: 0 }}>
                      <div
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          gap: 8,
                          flexWrap: 'wrap',
                        }}
                      >
                        <div
                          id={editorTitleId}
                          className="ol-modal-title"
                          style={{
                            fontSize: 15,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          <HeadingText>{t('style.pack.editorTitle')}</HeadingText>
                        </div>
                        {draft && (
                          <>
                            <Pill tone={draft.kind === 'builtin' ? 'outline' : 'blue'} size="sm">
                              {draft.kind === 'builtin'
                                ? t('style.pack.builtin')
                                : t('style.pack.imported')}
                            </Pill>
                            <Pill tone={modeTone(draft.baseMode)} size="sm">
                              {t(`style.modes.${draft.baseMode}.name`)}
                            </Pill>
                            {draft.active && (
                              <Pill tone="dark" size="sm">
                                {t('style.pack.active')}
                              </Pill>
                            )}
                            {dirty && (
                              <Pill tone="outline" size="sm">
                                {t('style.pack.unsaved')}
                              </Pill>
                            )}
                          </>
                        )}
                      </div>
                      <div
                        className="ol-text-description"
                        style={{
                          fontSize: 12,
                          color: 'var(--ol-ink-3)',
                          marginTop: 4,
                          lineHeight: 1.6,
                        }}
                      >
                        {workflowView === 'dictation'
                          ? t('style.pack.dictationPromptEditorDesc')
                          : t('style.pack.selectionPromptEditorDesc')}
                      </div>
                    </div>
                    <div
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        gap: 8,
                        flexShrink: 0,
                      }}
                    >
                      {draft && (
                        <Btn
                          variant={draft.active ? 'soft' : 'blue'}
                          size="sm"
                          icon="check"
                          disabled={draft.active || busy === 'activating'}
                          onClick={() => void handleActivate(draft)}
                        >
                          {draft.active ? t('style.pack.active') : t('style.pack.activate')}
                        </Btn>
                      )}
                      <Btn
                        variant="ghost"
                        size="sm"
                        iconOnly
                        onClick={closeEditor}
                        aria-label={t('style.pack.closeEditor')}
                      >
                        <Icon name="close" size={14} />
                      </Btn>
                    </div>
                  </div>
                </div>

                {!draft ? (
                  <div
                    style={{ padding: 28, color: 'var(--ol-ink-3)', fontSize: 13, lineHeight: 1.6 }}
                  >
                    {busy === 'loading' ? t('common.loading') : t('style.pack.summaryCurrentEmpty')}
                  </div>
                ) : (
                  <div className="ol-thinscroll ol-style-editor-body">

                    <div
                      className="ol-grid-12 ol-grid-fields"
                      data-columns={stackLayout ? '1' : undefined}
                    >
                      <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                        <span
                          style={{
                            fontSize: 12,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.fieldName')}
                        </span>
                        <TextField
                          value={draft.name}
                          onChange={(event) => patchDraft({ name: event.target.value })}
                        />
                      </label>
                      <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                        <span
                          style={{
                            fontSize: 12,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.fieldAuthor')}
                        </span>
                        <TextField
                          value={draft.author ?? ''}
                          onChange={(event) => patchDraft({ author: event.target.value || null })}
                          placeholder={t('style.pack.fieldAuthorPlaceholder')}
                        />
                      </label>
                      <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                        <span
                          style={{
                            fontSize: 12,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.fieldVersion')}
                        </span>
                        <TextField
                          value={draft.version}
                          onChange={(event) => patchDraft({ version: event.target.value })}
                        />
                      </label>
                      <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                        <span
                          style={{
                            fontSize: 12,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.fieldTags')}
                        </span>
                        <TextField
                          value={draft.tags.join(', ')}
                          onChange={(event) =>
                            patchDraft({
                              tags: event.target.value
                                .split(',')
                                .map((value) => value.trim())
                                .filter(Boolean),
                            })
                          }
                          placeholder={t('style.pack.fieldTagsPlaceholder')}
                        />
                      </label>
                    </div>

                    <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                      <span
                        style={{
                          fontSize: 12,
                          fontWeight: 'var(--ol-font-weight-semibold)',
                          color: 'var(--ol-ink)',
                        }}
                      >
                        {t('style.pack.fieldDescription')}
                      </span>
                      <textarea
                        value={draft.description}
                        onChange={(event) => patchDraft({ description: event.target.value })}
                        style={{ ...textareaStyle, minHeight: 86 }}
                      />
                    </label>

                    <div
                      className="ol-grid-12 ol-grid-fields"
                      data-columns={stackLayout ? '1' : undefined}
                    >
                      <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                        <span
                          style={{
                            fontSize: 12,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.fieldModel')}
                        </span>
                        <TextField
                          value={draft.recommendedModel ?? ''}
                          onChange={(event) =>
                            patchDraft({ recommendedModel: event.target.value || null })
                          }
                          placeholder={t('style.pack.fieldModelPlaceholder')}
                        />
                        <span
                          style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', lineHeight: 1.55 }}
                        >
                          {t('style.pack.fieldModelHint')}
                        </span>
                      </label>
                      <label style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                        <span
                          style={{
                            fontSize: 12,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.fieldCompatibility')}
                        </span>
                        <TextField
                          value={draft.compatibleAppVersion ?? ''}
                          onChange={(event) =>
                            patchDraft({ compatibleAppVersion: event.target.value || null })
                          }
                          placeholder={t('style.pack.fieldCompatibilityPlaceholder')}
                        />
                      </label>
                    </div>

                    {workflowView === 'dictation'
                      ? dictationPromptEditor
                      : selectionWorkflowEditors}

                    {workflowView === 'dictation' && (
                      <Card
                        padding={16}
                        style={{
                          background: 'var(--ol-style-subtle-bg)',
                          border: '0.5px solid var(--ol-line)',
                        }}
                      >
                        <div
                          style={{
                            display: 'flex',
                            alignItems: 'flex-start',
                            justifyContent: 'space-between',
                            gap: 12,
                            flexWrap: 'wrap',
                            marginBottom: 12,
                          }}
                        >
                          <div>
                            <div
                              style={{
                                fontSize: 13,
                                fontWeight: 'var(--ol-font-weight-semibold)',
                                color: 'var(--ol-ink)',
                              }}
                            >
                              {t('style.pack.runtimeTitle')}
                            </div>
                            <div
                              style={{
                                fontSize: 11.5,
                                color: 'var(--ol-ink-4)',
                                marginTop: 4,
                                lineHeight: 1.6,
                              }}
                            >
                              {t('style.pack.runtimeDesc')}
                            </div>
                          </div>
                        </div>

                        <div style={{ display: 'grid', gap: 8, marginBottom: 8 }}>
                          <DirectiveRow
                            title={t('style.pack.runtimeContextTitle')}
                            detail={t('style.pack.runtimeContextDesc')}
                            active={Boolean(runtimePreview?.contextPremise)}
                            activeLabel={t('style.pack.runtimeActive')}
                            inactiveLabel={t('style.pack.runtimeInactive')}
                            inactiveHint={t('style.pack.runtimeContextEmpty')}
                          />
                          <DirectiveRow
                            title={t('style.pack.runtimeHotwordTitle')}
                            detail={t('style.pack.runtimeHotwordDesc')}
                            active={Boolean(runtimePreview?.hotwordBlock)}
                            activeLabel={t('style.pack.runtimeActive')}
                            inactiveLabel={t('style.pack.runtimeInactive')}
                            inactiveHint={t('style.pack.runtimeHotwordEmpty')}
                          />
                          <DirectiveRow
                            title={t('style.pack.runtimeHistoryTitle')}
                            detail={t('style.pack.runtimeHistoryDesc')}
                            active={Boolean(runtimePreview?.historyInstruction)}
                            activeLabel={t('style.pack.runtimeActive')}
                            inactiveLabel={t('style.pack.runtimeInactive')}
                            inactiveHint={t('style.pack.runtimeHistoryEmpty')}
                          />
                        </div>
                        <div
                          style={{
                            fontSize: 11.5,
                            color: runtimePreviewError
                              ? 'var(--ol-red, #b91c1c)'
                              : 'var(--ol-ink-4)',
                            marginTop: 10,
                            lineHeight: 1.55,
                          }}
                        >
                          {runtimePreviewError
                            ? t('style.pack.runtimePreviewFailed', { err: runtimePreviewError })
                            : t('style.pack.runtimePreviewOmittedFrontApp')}
                        </div>
                      </Card>
                    )}

                    <div
                      style={{
                        padding: 14,
                        borderRadius: 'var(--ol-r-lg)',
                        background: 'var(--ol-style-subtle-bg)',
                        border: '0.5px solid var(--ol-line)',
                      }}
                    >
                      <div
                        style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 10 }}
                      >
                        <div
                          style={{
                            fontSize: 13,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.metaTitle')}
                        </div>
                        <Pill tone="default" size="sm">
                          {draft.id}
                        </Pill>
                      </div>
                      <div
                        className="ol-grid-12 ol-grid-meta"
                        data-columns={stackLayout ? '1' : undefined}
                      >
                        <MetaItem
                          label={t('style.pack.metaSource')}
                          value={
                            draft.kind === 'builtin'
                              ? t('style.pack.builtin')
                              : t('style.pack.imported')
                          }
                        />
                        <MetaItem
                          label={t('style.pack.metaBaseMode')}
                          value={t(`style.modes.${draft.baseMode}.name`)}
                        />
                        <MetaItem
                          label={t('style.pack.metaUpdatedAt')}
                          value={draft.updatedAt || '—'}
                        />
                      </div>
                    </div>

                    <div
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        gap: 12,
                        flexWrap: 'wrap',
                      }}
                    >
                      <div>
                        <div
                          style={{
                            fontSize: 13,
                            fontWeight: 'var(--ol-font-weight-semibold)',
                            color: 'var(--ol-ink)',
                          }}
                        >
                          {t('style.pack.examplesTitle')}
                        </div>
                        <div style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', marginTop: 4 }}>
                          {t('style.pack.examplesDesc')}
                        </div>
                      </div>
                      <Btn variant="ghost" icon="plus" onClick={appendExample}>
                        {t('style.pack.addExample')}
                      </Btn>
                    </div>

                    <div style={{ display: 'grid', gap: 12 }}>
                      {draft.examples.length === 0 && (
                        <EmptyState
                          size="row"
                          kind="first-use"
                          title={t('emptyStates.firstUse.examplesTitle')}
                          primaryAction={{
                            label: t('emptyStates.firstUse.examplesAdd'),
                            icon: 'plus',
                            onClick: appendExample,
                          }}
                        />
                      )}

                      {draft.examples.map((example, index) => (
                        <Card
                          key={`${draft.id}-example-${index}`}
                          padding={16}
                          style={{
                            background: 'var(--ol-style-editor-bg)',
                          }}
                        >
                          <div
                            style={{
                              display: 'flex',
                              alignItems: 'center',
                              justifyContent: 'space-between',
                              gap: 12,
                              marginBottom: 12,
                            }}
                          >
                            <TextField
                              value={example.title ?? ''}
                              onChange={(event) =>
                                patchExample(index, { title: event.target.value })
                              }
                              style={{
                                fontWeight: 'var(--ol-font-weight-semibold)',
                              }}
                              placeholder={t('style.pack.exampleTitlePlaceholder', {
                                index: index + 1,
                              })}
                            />
                            <Btn
                              variant="secondary"
                              size="sm"
                              iconOnly
                              tone="danger"
                              onClick={() => removeExample(index)}
                              aria-label={t('common.delete')}
                            >
                              <Icon name="trash" size={15} />
                            </Btn>
                          </div>

                          <div
                            className="ol-grid-12 ol-grid-fields"
                            data-columns={stackLayout ? '1' : undefined}
                          >
                            <div
                              style={{
                                borderRadius: 'var(--ol-r-lg)',
                                border: '0.5px solid var(--ol-line)',
                                background: 'var(--ol-style-subtle-bg)',
                                padding: 14,
                              }}
                            >
                              <div
                                style={{
                                  display: 'flex',
                                  alignItems: 'center',
                                  gap: 8,
                                  marginBottom: 10,
                                }}
                              >
                                <Pill tone="outline" size="sm">
                                  {t('style.pack.exampleInput')}
                                </Pill>
                              </div>
                              <textarea
                                value={example.input}
                                onChange={(event) =>
                                  patchExample(index, { input: event.target.value })
                                }
                                style={{
                                  ...textareaStyle,
                                  minHeight: 120,
                                  background: 'var(--ol-style-input-bg)',
                                }}
                              />
                            </div>

                            <div
                              style={{
                                borderRadius: 'var(--ol-r-lg)',
                                border: '0.5px solid rgba(37,99,235,0.16)',
                                background: 'var(--ol-style-subtle-bg)',
                                padding: 14,
                              }}
                            >
                              <div
                                style={{
                                  display: 'flex',
                                  alignItems: 'center',
                                  gap: 8,
                                  marginBottom: 10,
                                }}
                              >
                                <Pill tone="blue" size="sm">
                                  {t('style.pack.exampleOutput')}
                                </Pill>
                              </div>
                              <textarea
                                value={example.output}
                                onChange={(event) =>
                                  patchExample(index, { output: event.target.value })
                                }
                                style={{
                                  ...textareaStyle,
                                  minHeight: 120,
                                  background: 'var(--ol-style-input-bg)',
                                }}
                              />
                            </div>
                          </div>
                        </Card>
                      ))}
                    </div>
                  </div>
                )}

                {draft && (
                  <div className="ol-style-editor-dock">
                    <div className="ol-style-editor-pill">
                      <Btn
                        variant="ghost"
                        size="sm"
                        icon="archive"
                        onClick={() => void handleExportZip()}
                        disabled={busy === 'exporting'}
                      >
                        {t('style.pack.exportZip')}
                      </Btn>
                      <span
                        title={
                          draft.kind === 'builtin'
                            ? t('style.pack.publishBuiltinRejected')
                            : !canPublish
                              ? t('style.pack.publishDisabledHint')
                              : ''
                        }
                      >
                        <Btn
                          variant="ghost"
                          size="sm"
                          icon="cloud"
                          onClick={() => void handlePublishToMarketplace()}
                          disabled={
                            !canPublish || draft.kind === 'builtin' || busy === 'exporting'
                          }
                        >
                          {draft.originPackId
                            ? t('style.pack.updateMarketplace')
                            : t('style.pack.publishMarketplace')}
                        </Btn>
                      </span>
                    </div>

                    <div className="ol-style-editor-pill ol-style-editor-pill--end">
                      {dirty && (
                        <Btn
                          variant="ghost"
                          size="sm"
                          icon="refresh"
                          onClick={discardDraftChanges}
                        >
                          {t('style.pack.revert')}
                        </Btn>
                      )}
                      {draft.kind === 'builtin' ? (
                        <Btn
                          variant="ghost"
                          size="sm"
                          icon="refresh"
                          onClick={() => void handleResetBuiltin()}
                          disabled={busy === 'resetting'}
                        >
                          {t('style.pack.resetBuiltin')}
                        </Btn>
                      ) : (
                        <Btn
                          variant="ghost"
                          size="sm"
                          tone="danger"
                          icon="trash"
                          onClick={() => void handleDeleteImported()}
                          disabled={busy === 'deleting'}
                        >
                          {t('style.pack.deleteImported')}
                        </Btn>
                      )}
                      <Btn
                        variant={dirty ? 'blue' : 'soft'}
                        size="sm"
                        icon="check"
                        onClick={() => void handleSave()}
                        disabled={!dirty || busy === 'saving'}
                      >
                        {busy === 'saving' ? t('common.saving') : t('style.pack.save')}
                      </Btn>
                    </div>
                  </div>
                )}
              </Card>
        )}
      />
    </>
  );
}

const StylePackGrid = memo(function StylePackGrid({
  bodyPacks,
  loading,
  workflowView,
  selectionPolishPackId,
  marketplaceDevLogin,
  busy,
  stackLayout,
  reducedMotion,
  editorOpen,
  t,
  onSavedIcon,
  onIconStatus,
  onActivatePack,
  onExportPack,
  onEditPack,
  onDeletePack,
  onCreatePack,
}: {
  bodyPacks: StylePack[];
  loading: boolean;
  workflowView: 'dictation' | 'selection';
  selectionPolishPackId: string;
  marketplaceDevLogin: string;
  busy: string | null;
  stackLayout: boolean;
  reducedMotion: boolean;
  editorOpen: boolean;
  t: TFunction;
  onSavedIcon: (saved: StylePack) => void;
  onIconStatus: (failed: boolean, message: string) => void;
  onActivatePack: (pack: StylePack, selection: boolean) => void;
  onExportPack: (pack: StylePack) => void;
  onEditPack: (pack: StylePack) => void;
  onDeletePack: (pack: StylePack) => void;
  onCreatePack: () => void;
}) {
  const motionTokens = useMotionTokens();
  return (
    <div
      className="ol-thinscroll"
      style={{ padding: 18, overflow: 'auto', flex: '1 1 0', minHeight: 0 }}
    >
      {loading ? (
        <div
          className="ol-grid-auto-cards ol-grid-12 ol-grid-cards"
          data-columns={stackLayout ? '1' : undefined}
          role="status"
          aria-busy="true"
          aria-label={t('common.loading')}
        >
          {Array.from({ length: 4 }, (_, index) => (
            <div
              key={index}
              className="ol-skeleton"
              aria-hidden="true"
              style={{ minHeight: 204, borderRadius: 'var(--ol-r-lg)' }}
            />
          ))}
        </div>
      ) : (
        <div
          className="ol-grid-auto-cards ol-grid-12 ol-grid-cards"
          data-columns={stackLayout ? '1' : undefined}
          style={{ position: 'relative' }}
        >
          <AnimatePresence initial={false}>
            {bodyPacks.map((pack, index) => {
              const isBuiltin = pack.kind === 'builtin';
              const presentation = getStylePackPresentation(pack, t);
              const isCurrentForView =
                workflowView === 'selection' ? pack.id === selectionPolishPackId : pack.active;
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
                <DismissibleCard
                  key={pack.id}
                  dismissible={!isBuiltin && busy !== 'deleting'}
                  resetOnDismiss
                  onDismiss={() => onDeletePack(pack)}
                  data-ol-style-pack={pack.id}
                  data-active={isCurrentForView ? 'true' : undefined}
                  layout={reducedMotion ? false : 'position'}
                  initial={
                    editorOpen
                      ? false
                      : { opacity: 0, y: reducedMotion ? 0 : motionTokens.list.offset }
                  }
                  animate={{ opacity: 1, y: 0 }}
                  exit={{
                    opacity: 0,
                    transition: { duration: exitDuration, ease: motionCurve.in },
                  }}
                  transition={{
                    opacity: {
                      duration: Math.min(enterDuration, enterDuration * 0.65),
                      delay,
                      ease: motionCurve.out,
                    },
                    y: { duration: enterDuration, delay, ease: motionCurve.out },
                    layout: {
                      duration: scaledDuration(motionTokens.list.collapseMs, 'list', motionTokens) / 1000,
                      ease: motionCurve.move,
                    },
                  }}
                style={{
                  display: 'flex',
                  flexDirection: 'column',
                  textAlign: 'left',
                  position: 'relative',
                  border: 0,
                  background: isCurrentForView ? 'var(--ol-blue-soft)' : 'var(--ol-surface)',
                  borderRadius: 'var(--ol-r-lg)',
                  padding: 16,
                  boxShadow: 'none',
                  cursor: 'default',
                  minHeight: 204,
                }}
              >
                <div
                  style={{
                    display: 'flex',
                    alignItems: 'flex-start',
                    justifyContent: 'space-between',
                    gap: 10,
                    marginBottom: 10,
                  }}
                >
                  <div style={{ minWidth: 0 }}>
                    <div
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        gap: 8,
                        flexWrap: 'wrap',
                      }}
                    >
                      <div
                        className="ol-card-title"
                        style={{
                          fontSize: 15,
                          fontWeight: 'var(--ol-font-weight-semibold)',
                          color: 'var(--ol-style-card-ink)',
                        }}
                      >
                        <HeadingText>{presentation.name}</HeadingText>
                      </div>
                      <Pill tone="outline" size="sm">
                        {isBuiltin ? t('style.pack.builtin') : t('style.pack.imported')}
                      </Pill>
                      {pack.originAuthorLogin &&
                        pack.originAuthorLogin !== marketplaceDevLogin && (
                          <span
                            title={t('style.pack.derivativeBadge', {
                              login: pack.originAuthorLogin,
                            })}
                          >
                            <Pill tone="ok" size="sm">
                              {t('style.pack.derivativeBadge', {
                                login: pack.originAuthorLogin,
                              })}
                            </Pill>
                          </span>
                        )}
                      {isCurrentForView && (
                        <span
                          style={{
                            display: 'inline-flex',
                            alignItems: 'center',
                            gap: 4,
                            color: 'var(--ol-blue)',
                          }}
                        >
                          <Icon name="check" size={14} />
                          <Pill tone="outline" size="sm">
                            {t('style.pack.current')}
                          </Pill>
                        </span>
                      )}
                    </div>
                    <ExpandableText text={presentation.description || presentation.name} />
                  </div>
                  <StylePackIconPicker pack={pack} onSaved={onSavedIcon} onStatus={onIconStatus} />
                </div>

                <div
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 8,
                    flexWrap: 'wrap',
                    minHeight: 24,
                    marginBottom: 12,
                  }}
                >
                  <Pill tone="default" size="sm">
                    {workflowView === 'selection'
                      ? t('style.pack.writtenPolish')
                      : t(`style.modes.${pack.baseMode}.name`)}
                  </Pill>
                  {presentation.tags
                    .filter(
                      (tag) =>
                        tag !== presentation.name &&
                        tag !==
                          (workflowView === 'selection'
                            ? t('style.pack.writtenPolish')
                            : t(`style.modes.${pack.baseMode}.name`)),
                    )
                    .slice(0, 1)
                    .map((tag) => (
                      <Pill key={`${pack.id}-${tag}`} tone="default" size="sm">
                        {tag}
                      </Pill>
                    ))}
                </div>

                <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 'auto' }}>
                  <Btn
                    size="sm"
                    variant={isCurrentForView ? 'soft' : 'blue'}
                    disabled={isCurrentForView || busy === 'activating'}
                    onClick={() => onActivatePack(pack, workflowView === 'selection')}
                  >
                    {isCurrentForView
                      ? t('style.pack.current')
                      : workflowView === 'selection'
                        ? t('style.pack.useForSelection')
                        : t('style.pack.activate')}
                  </Btn>
                  <Btn
                    size="sm"
                    variant="ghost"
                    icon="archive"
                    disabled={busy === 'exporting'}
                    onClick={() => onExportPack(pack)}
                  >
                    {t('style.pack.exportShort')}
                  </Btn>
                  <Btn
                    size="sm"
                    variant="ghost"
                    icon="pencil"
                    disabled={isBuiltin}
                    onClick={() => onEditPack(pack)}
                  >
                    {t('style.pack.edit')}
                  </Btn>
                  {!isBuiltin && (
                    <Btn
                      variant="ghost"
                      size="sm"
                      iconOnly
                      tone="danger"
                      className="ol-style-pack-delete"
                      onClick={() => onDeletePack(pack)}
                      disabled={busy === 'deleting'}
                      aria-label={t('style.pack.deleteImported')}
                      title={t('style.pack.deleteImported')}
                    >
                      <Icon name="trash" size={14} />
                    </Btn>
                  )}
                </div>
              </DismissibleCard>
            );
          })}
          </AnimatePresence>
          <Btn
            key="add-new-pack-btn"
            variant="secondary"
            disabled={busy === 'creating'}
            aria-label={t('style.pack.addPackTileTitle')}
            onClick={onCreatePack}
            style={{
              flexDirection: 'column',
              gap: 8,
              minHeight: 204,
            }}
          >
            <div
              style={{
                width: 44,
                height: 44,
                borderRadius: 'var(--ol-radius)',
                display: 'inline-flex',
                alignItems: 'center',
                justifyContent: 'center',
                background: 'var(--ol-surface-2)',
                color: 'var(--ol-ink-2)',
              }}
            >
              <Icon name="plus" size={22} />
            </div>
            <div
              style={{
                fontSize: 14,
                fontWeight: 'var(--ol-font-weight-semibold)',
                color: 'var(--ol-ink-2)',
              }}
            >
              {t('style.pack.addPackTileTitle')}
            </div>
            <div
              style={{
                fontSize: 12,
                color: 'var(--ol-ink-4)',
                lineHeight: 1.55,
                maxWidth: 220,
              }}
            >
              {t('style.pack.addPackTileHint')}
            </div>
          </Btn>
        </div>
      )}
    </div>
  );
});

function MetaItem({ label, value }: { label: string; value: string }) {
  return (
    <div
      style={{
        borderRadius: 'var(--ol-r-lg)',
        border: '0.5px solid var(--ol-line)',
        background: 'var(--ol-style-input-bg)',
        padding: '10px 12px',
      }}
    >
      <div
        style={{
          fontSize: 11,
          textTransform: 'uppercase',
          letterSpacing: '.08em',
          color: 'var(--ol-ink-4)',
          marginBottom: 6,
        }}
      >
        {label}
      </div>
      <div
        style={{
          fontSize: 12.5,
          lineHeight: 1.5,
          color: 'var(--ol-ink-2)',
          overflowWrap: 'anywhere',
        }}
      >
        {value}
      </div>
    </div>
  );
}

function DirectiveRow({
  title,
  detail,
  active,
  activeLabel,
  inactiveLabel,
  inactiveHint,
}: {
  title: string;
  detail: string;
  active: boolean;
  activeLabel: string;
  inactiveLabel: string;
  inactiveHint: string;
}) {
  return (
    <div
      style={{
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: 12,
        padding: '10px 12px',
        borderRadius: 'var(--ol-r-lg)',
        border: '0.5px solid var(--ol-line)',
        background: 'var(--ol-style-input-bg)',
      }}
    >
      <div style={{ minWidth: 0 }}>
        <div
          style={{
            fontSize: 12.5,
            fontWeight: 'var(--ol-font-weight-semibold)',
            color: 'var(--ol-ink)',
          }}
        >
          {title}
        </div>
        <div style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', lineHeight: 1.5, marginTop: 2 }}>
          {active ? detail : inactiveHint}
        </div>
      </div>
      <Pill tone={active ? 'blue' : 'outline'} size="sm">
        {active ? activeLabel : inactiveLabel}
      </Pill>
    </div>
  );
}

const textareaStyle: CSSProperties = {
  width: '100%',
  boxSizing: 'border-box',
  padding: '11px 12px',
  borderRadius: 'var(--ol-r-lg)',
  border: '0.5px solid var(--ol-line-strong)',
  background: 'var(--ol-style-input-bg)',
  color: 'var(--ol-ink)',
  font: 'inherit',
  fontSize: 12.5,
  lineHeight: 1.65,
  resize: 'vertical',
};
