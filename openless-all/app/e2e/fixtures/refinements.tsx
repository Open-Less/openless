import React, { useEffect, useState, useRef } from 'react';
import { createRoot } from 'react-dom/client';
import { AnimatePresence } from 'framer-motion';
import { i18nReady } from '../../src/i18n';
import { useSpringReorder } from '../../src/lib/useSpringReorder';
import { initInteractionMode } from '../../src/lib/interactionMode';
import { Toggle } from '../../src/ui/controls/SettingRow';
import { Button } from '../../src/ui/controls/Button';
import { Collapse, ExpandableText } from '../../src/components/ui/Disclosure';
import { SelectLite } from '../../src/ui/controls/SelectLite';
import { Select } from '../../src/ui/controls/Select';
import { AppViewport } from '../../src/ui/layout/AppViewport';
import { Modal, PresenceModal } from '../../src/ui/overlays/Modal';
import { ChoiceChips } from '../../src/components/ui/ChoiceChips';
import { DownloadDialog, type SidebarModelEntry } from '../../src/features/local-asr/components';
import { DismissibleCard } from '../../src/components/ui/DismissibleCard';
import { cardDeparture } from '../../src/lib/cardDeparture';
import '../../src/styles/tokens.css';
import '../../src/styles/global.css';
import '../../src/styles/refinements.css';

function Fixture() {
  const [items, setItems] = useState([
    { id: 'Alpha' },
    { id: 'Beta' },
    { id: 'Gamma' },
    { id: 'Delta' },
  ]);
  const [commits, setCommits] = useState(0);
  const reorder = useSpringReorder(items, (next) => {
    setItems(next);
    setCommits((count) => count + 1);
  });
  const [toggles, setToggles] = useState([false, true, false]);
  const [chip, setChip] = useState('one');
  const [deleted, setDeleted] = useState(false);
  const card = useRef<HTMLDivElement>(null);
  const dismiss = async () => {
    await cardDeparture(card.current ?? undefined);
    setDeleted(true);
  };
  return (
    <main style={{ overflow: 'auto', width: '100%', padding: 24 }}>
      <div
        data-testid="reorder"
        ref={reorder.list}
        className="ol-reorder-list"
        style={{ display: 'flex', flexDirection: 'column', gap: 8, width: 400 }}
      >
        {items.map((item) => (
          <div
            key={item.id}
            data-row={item.id}
            ref={(el) => {
              if (el) reorder.rows.current.set(item.id, el);
              else reorder.rows.current.delete(item.id);
            }}
            style={{
              height: 64,
              background: 'var(--ol-surface-2)',
              display: 'flex',
              alignItems: 'center',
            }}
          >
            <button
              className="ol-drag-handle"
              aria-label={item.id}
              onPointerDown={(e) => reorder.onPointerDown(e, item.id)}
              onKeyDown={(e) => reorder.onKeyDown(e, item.id)}
            >
              ⠿
            </button>
            {item.id}
          </div>
        ))}
      </div>
      <output data-testid="commits">{commits}</output>
      <div data-ol-toggle-group style={{ display: 'flex', gap: 24, padding: 24 }}>
        {toggles.map((on, i) => (
          <Toggle
            key={i}
            on={on}
            label={`Switch ${i}`}
            onToggle={(next) =>
              setToggles((current) => current.map((value, index) => (i === index ? next : value)))
            }
          />
        ))}
      </div>
      <div style={{ width: 320 }}>
        <ExpandableText
          text={Array.from({ length: 20 }, (_, i) => `第 ${i + 1} 行 · Readable content.`).join(
            '\n',
          )}
        />
      </div>
      <ChoiceChips
        value={chip}
        onChange={setChip}
        label="Choices"
        options={[
          { value: 'one', label: 'One' },
          { value: 'two', label: 'Two' },
          { value: 'three', label: 'Three' },
        ]}
      />
      <AnimatePresence>
        <>
          {!deleted && (
            <DismissibleCard
              key="card"
              ref={card}
              dismissible
              onDismiss={() => void dismiss()}
              data-testid="card"
              exit={{ opacity: 0 }}
              style={{ width: 320, height: 120, padding: 18, background: 'var(--ol-surface-2)' }}
            >
              <span>Swipe this card</span>
              <button onClick={() => void dismiss()}>Delete</button>
            </DismissibleCard>
          )}
        </>
      </AnimatePresence>
      {deleted && <button onClick={() => setDeleted(false)}>Undo</button>}
      <LiveSelectFixture />
      <NoticeFixture />
      <ModalFixture />
      <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 16 }}>
        <Button variant="primary" icon="plus">Material primary</Button>
        <Button variant="secondary" size="lg" icon="plus">Material secondary</Button>
        <Button variant="tertiary" size="sm">Material tertiary</Button>
        <Button variant="ghost">Material ghost</Button>
        <Button variant="text">Material text</Button>
        <Button variant="primary" disabled>Material disabled</Button>
      </div>
    </main>
  );
}
function LiveSelectFixture() {
  const [pulse, setPulse] = useState(0);
  const [value, setValue] = useState('item-0');
  const [searched, setSearched] = useState('item-0');
  useEffect(() => {
    const timer = window.setInterval(() => setPulse((current) => current + 1), 120);
    return () => window.clearInterval(timer);
  }, []);
  const options = Array.from({ length: 60 }, (_, index) => ({
    value: `item-${index}`,
    label: `Option ${index}`,
    trailing: <span>{pulse}</span>,
  }));
  return (
    <section style={{ display: 'flex', gap: 20, padding: '24px 0' }}>
      <SelectLite ariaLabel="Long menu" value={value} onChange={setValue} options={options} />
      <SelectLite
        ariaLabel="Searchable menu"
        value={searched}
        onChange={setSearched}
        options={options}
        searchable
        searchPlaceholder="Search options"
      />
    </section>
  );
}
function NoticeFixture() {
  const [open, setOpen] = useState(false);
  return (
    <section style={{ width: 400 }}>
      <button onClick={() => setOpen((value) => !value)}>Toggle notice</button>
      <Collapse open={open}>
        <div data-testid="notice" style={{ height: 100, padding: 16 }}>
          Working status
        </div>
      </Collapse>
      <p data-testid="following">Following content</p>
    </section>
  );
}
function ModalFixture() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button onClick={() => setOpen(true)}>Open modal fixture</button>
      <PresenceModal
        open={open}
        labelledBy="fixture-modal-title"
        onClose={() => setOpen(false)}
        render={() => (
          <>
            <h2 id="fixture-modal-title">Modal fixture</h2>
            <button onClick={() => setOpen(false)}>Close modal fixture</button>
          </>
        )}
      />
    </>
  );
}
const catalogEntries: SidebarModelEntry[] = [
  { id: 'qwen', name: 'Fixture Qwen', engine: 'qwen3', isDownloaded: false, isDownloading: false, isActive: false },
  { id: 'whisper', name: 'Fixture Whisper', engine: 'whisper', isDownloaded: false, isDownloading: false, isActive: false },
];

function CatalogFixture() {
  const [mirror, setMirror] = useState('official');
  const [selected, setSelected] = useState('qwen');
  return (
    <DownloadDialog
      mirror={{ label: 'Download mirror', value: mirror, onChange: setMirror, options: [
        { value: 'official', label: 'Official' }, { value: 'mirror', label: 'Mirror' },
      ] }}
      entries={catalogEntries}
      selectedId={selected}
      onSelect={setSelected}
      sizeOf={() => null}
      fileCountOf={() => null}
      hfCardOf={() => null}
      busy={false}
      loading={false}
      error={null}
      onRetryCatalog={() => {}}
      onRetryCard={() => {}}
      onStart={() => {}}
      onClose={() => {}}
    />
  );
}

function SelectHandoffFixture() {
  const mode = new URLSearchParams(location.search).get('handoff');
  const [parent, setParent] = useState(true);
  const [child, setChild] = useState(false);
  const [disabled, setDisabled] = useState(false);
  const [mounted, setMounted] = useState(true);
  const [externalOpen, setExternalOpen] = useState(false);
  const [value, setValue] = useState('official');
  const [requests, setRequests] = useState<boolean[]>([]);
  const [observed, setObserved] = useState('');
  const [complete, setComplete] = useState(false);
  const once = useRef(false);
  const request = (next: boolean) => {
    setRequests((current) => [...current, next]);
    if (mode === 'held' && next) setExternalOpen(true);
    if (!next || once.current) return;
    once.current = true;
    if (mode === 'disabled') setDisabled(true);
    if (mode === 'removed') setMounted(false);
    if (mode === 'new-layer') setChild(true);
    if (mode === 'new-intent') {
      document.querySelector('[aria-label="Handoff mirror"]')!.dispatchEvent(
        new MouseEvent('mousedown', { button: 0, bubbles: true }),
      );
    }
    if (mode !== 'accepted' && mode !== 'ime') return;
    const trigger = document.querySelector<HTMLElement>('[aria-label="Handoff mirror"]')!;
    const dialog = trigger.closest<HTMLElement>('[role="dialog"]')!;
    // Root has accepted this native click request but has not yet committed open.
    setObserved(trigger.getAttribute('aria-expanded') ?? 'missing');
    dialog.focus();
    if (mode === 'ime') {
      dialog.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
      dialog.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }));
    }
    dialog.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  };
  return <>
    <output data-testid="handoff-requests">{JSON.stringify(requests)}</output>
    <output data-testid="handoff-observed">{observed}</output>
    <output data-testid="handoff-complete">{String(complete)}</output>
    {parent && <Modal labelledBy="handoff-title" onClose={() => setParent(false)}>
      <h2 id="handoff-title">Handoff dialog</h2>
      {mounted && <Select
        ariaLabel="Handoff mirror" value={value} onChange={setValue} disabled={disabled}
        options={[{ value: 'official', label: 'Official' }, { value: 'mirror', label: 'Mirror' }]}
        open={mode === 'held' ? externalOpen : mode === 'refused' ? false : undefined}
        onOpenChange={request} onOpenChangeComplete={setComplete}
      />}
    </Modal>}
    {child && <Modal labelledBy="handoff-child-title" onClose={() => setChild(false)}>
      <h2 id="handoff-child-title">Handoff child</h2>
      <button onClick={() => setChild(false)}>Close child</button>
    </Modal>}
  </>;
}

initInteractionMode();
void i18nReady.then(() =>
  createRoot(document.getElementById('root')!).render(
    <React.StrictMode>
      <AppViewport>
        {new URLSearchParams(location.search).has('handoff') ? <SelectHandoffFixture /> :
          new URLSearchParams(location.search).has('catalog') ? <CatalogFixture /> : <Fixture />}
      </AppViewport>
    </React.StrictMode>,
  ),
);
