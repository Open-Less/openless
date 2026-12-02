import type { CSSProperties } from 'react';

/**
 * Shape-matched loading skeletons used while data is fetched so panels never
 * flash raw "Loading..." text or premature empty states before data arrives.
 */
export function SettingsRowsSkeleton({
  rows = 3,
  label,
  style,
}: {
  rows?: number;
  label: string;
  style?: CSSProperties;
}) {
  return (
    <div
      role="status"
      aria-busy="true"
      aria-label={label}
      style={{ display: 'flex', flexDirection: 'column', gap: 14, ...style }}
    >
      {Array.from({ length: rows }, (_, index) => (
        <div
          key={index}
          aria-hidden="true"
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 16,
          }}
        >
          <div style={{ display: 'flex', flexDirection: 'column', gap: 6, flex: 1, minWidth: 0 }}>
            <div
              className="ol-skeleton"
              style={{
                height: 14,
                width: `${46 + ((index * 17) % 28)}%`,
                borderRadius: 6,
              }}
            />
            <div
              className="ol-skeleton"
              style={{
                height: 11,
                width: `${62 + ((index * 13) % 24)}%`,
                borderRadius: 5,
                opacity: 0.7,
              }}
            />
          </div>
          <div
            className="ol-skeleton"
            style={{ width: 64, height: 28, borderRadius: 999, flexShrink: 0 }}
          />
        </div>
      ))}
    </div>
  );
}
