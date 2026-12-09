import { useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { KubaiLineIcon } from '../../components/KubaiLineIcon';
import { Button } from '../../ui/controls/Button';
import { Segmented } from '../../ui/controls/Segmented';
import { Select } from '../../ui/controls/Select';
import { FieldFrame } from '../../ui/controls/TextField';
import { VocabularyDialog } from './VocabularyDialog';
import {
  jsonWords,
  parseVocabularyFile,
  pastedWords,
  previewVocabularyImport,
  type VocabularyImportSheet,
} from './vocabularyImport';

function formatError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'object' && error !== null && 'message' in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === 'string') return message;
  }
  return String(error);
}

export function VocabularyBatchImport({
  targetName,
  existing,
  onClose,
  onImport,
}: {
  targetName: string;
  existing: string[];
  onClose: () => void;
  onImport: (phrases: string[], skipped: number) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [mode, setMode] = useState<'paste' | 'json' | 'file'>('paste');
  const [paste, setPaste] = useState('');
  const [json, setJson] = useState('');
  const [sheets, setSheets] = useState<VocabularyImportSheet[]>([]);
  const [sheet, setSheet] = useState(0);
  const [column, setColumn] = useState(0);
  const [skipHeader, setSkipHeader] = useState(false);
  const [reading, setReading] = useState(false);
  const [selectedFileName, setSelectedFileName] = useState<string | null>(null);
  const [fileError, setFileError] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const fileRequest = useRef(0);
  const rows = sheets[sheet]?.rows;
  const columnCount = useMemo(
    () => rows?.reduce((width, row) => Math.max(width, row.length), 0) ?? 0,
    [rows],
  );
  const { preview, invalid } = useMemo(() => {
    try {
      const values =
        mode === 'file'
          ? (rows ?? []).slice(skipHeader ? 1 : 0).map((row) => row[column])
          : mode === 'json'
            ? json.trim()
              ? jsonWords(json)
              : []
            : paste
              ? pastedWords(paste)
              : [];
      return { preview: previewVocabularyImport(values, existing), invalid: false };
    } catch {
      return { preview: null, invalid: true };
    }
  }, [mode, rows, skipHeader, column, json, paste, existing]);

  const loadFile = async (file: File) => {
    const request = ++fileRequest.current;
    setFileError(false);
    setReading(true);
    setSheets([]);
    setSheet(0);
    setColumn(0);
    try {
      const result = await parseVocabularyFile(file);
      if (fileRequest.current === request) setSheets(result);
    } catch {
      if (fileRequest.current === request) setFileError(true);
    } finally {
      if (fileRequest.current === request) setReading(false);
    }
  };

  const submit = async () => {
    if (saving || reading || !preview?.phrases.length) return;
    setSaving(true);
    setSaveError(null);
    try {
      await onImport(preview.phrases, preview.skipped);
    } catch (error) {
      setSaveError(formatError(error));
      setSaving(false);
    }
  };

  return (
    <VocabularyDialog
      title={t('vocabGroups.import')}
      desc={t('vocabGroups.importTarget', { name: targetName })}
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <div className="ol-vocab-group-form">
        <Segmented
          value={mode}
          label={t('vocabGroups.import')}
          onChange={(next) => {
            setMode(next);
            setSaveError(null);
          }}
          disabled={saving}
          options={[
            { value: 'paste', label: t('vocabGroups.paste') },
            { value: 'json', label: 'JSON' },
            { value: 'file', label: 'CSV / XLSX' },
          ]}
        />
        {mode !== 'file' ? (
          <label>
            {t(mode === 'json' ? 'vocabGroups.json' : 'vocabGroups.lines')}
            <FieldFrame className="ol-vocab-textarea-frame">
              <textarea
                className="ol-field-control ol-vocab-textarea"
                rows={7}
                value={mode === 'json' ? json : paste}
                disabled={saving}
                onChange={(event) => {
                  setSaveError(null);
                  (mode === 'json' ? setJson : setPaste)(event.target.value);
                }}
              />
            </FieldFrame>
          </label>
        ) : (
          <>
            <label>
              {t('vocabGroups.file')}
              <span className="ol-field ol-vocab-file-picker" data-disabled={saving || undefined}>
                <KubaiLineIcon name="import" size={15} />
                <span className="ol-vocab-file-name">
                  {selectedFileName ?? 'CSV / XLSX'}
                </span>
                <input
                  className="ol-vocab-file-input"
                  type="file"
                  accept=".csv,.xlsx"
                  disabled={saving}
                  onChange={(event) => {
                    const file = event.target.files?.[0];
                    if (file) {
                      setSelectedFileName(file.name);
                      setSaveError(null);
                      void loadFile(file);
                    }
                  }}
                />
              </span>
            </label>
            {reading && (
              <p className="ol-vocab-group-status" role="status">
                {t('common.loading')}
              </p>
            )}
            {fileError && (
              <p className="ol-vocab-group-error" role="alert">
                {t('vocabGroups.invalidFile')}
              </p>
            )}
            {sheets.length > 1 && (
              <div className="ol-vocab-group-field">
                <span className="ol-vocab-group-field-label">{t('vocabGroups.sheet')}</span>
                <Select
                  ariaLabel={t('vocabGroups.sheet')}
                  value={String(sheet)}
                  disabled={saving}
                  style={{ width: '100%' }}
                  onChange={(value) => {
                    setSheet(Number(value));
                    setColumn(0);
                  }}
                  options={sheets.map(({ name }, index) => ({
                    value: String(index),
                    label: name,
                  }))}
                />
              </div>
            )}
            {columnCount > 0 && (
              <>
                <div className="ol-vocab-group-field">
                  <span className="ol-vocab-group-field-label">{t('vocabGroups.column')}</span>
                  <Select
                    ariaLabel={t('vocabGroups.column')}
                    value={String(column)}
                    disabled={saving}
                    style={{ width: '100%' }}
                    onChange={(value) => setColumn(Number(value))}
                    options={Array.from({ length: columnCount }, (_, index) => {
                      const first = rows?.[0]?.[index];
                      const label = t('vocabGroups.columnNumber', { number: index + 1 });
                      return {
                        value: String(index),
                        label:
                          typeof first === 'string' && first.trim()
                            ? `${label} · ${first}`
                            : label,
                      };
                    })}
                  />
                </div>
                <label className="ol-vocab-group-checkbox">
                  <input
                    type="checkbox"
                    checked={skipHeader}
                    disabled={saving}
                    onChange={(event) => setSkipHeader(event.target.checked)}
                  />
                  {t('vocabGroups.skipHeader')}
                </label>
              </>
            )}
          </>
        )}
        {invalid && (
          <p className="ol-vocab-group-error" role="alert">
            {t(mode === 'json' ? 'vocabGroups.invalidJson' : 'vocabGroups.invalidPaste')}
          </p>
        )}
        {preview && (mode !== 'file' || (!reading && !fileError)) && (
          <div className="ol-vocab-import-preview">
            <p role="status">
              {t('vocabGroups.importSummary', {
                added: preview.phrases.length,
                skipped: preview.skipped,
              })}
            </p>
            {preview.phrases.length > 0 && <p>{preview.phrases.slice(0, 5).join(' · ')}</p>}
          </div>
        )}
        {saveError && (
          <p className="ol-vocab-group-error" role="alert">
            {saveError}
          </p>
        )}
        <div className="ol-vocab-group-footer">
          <Button variant="ghost" disabled={saving} onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="blue"
            disabled={saving || reading || !preview?.phrases.length}
            onClick={() => void submit()}
          >
            {t('vocabGroups.confirmImport')}
          </Button>
        </div>
      </div>
    </VocabularyDialog>
  );
}
