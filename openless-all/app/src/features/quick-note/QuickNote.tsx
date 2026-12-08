import { History } from '../history/History';

export function QuickNote() {
  return (
    <div
      style={{ display: 'flex', flexDirection: 'column', gap: 12, height: '100%', minHeight: 0 }}
    >
      <div style={{ flex: 1, minHeight: 0 }}>
        <History quickNotesOnly />
      </div>
    </div>
  );
}
