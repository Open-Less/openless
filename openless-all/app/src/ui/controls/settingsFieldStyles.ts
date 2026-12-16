import type { CSSProperties } from 'react';
export const inputStyle: CSSProperties = {
  flex: 1,
  height: 32,
  padding: '0 10px',
  border: '0.5px solid var(--ol-line-strong)',
  borderRadius: 'var(--ol-control-radius)',
  fontSize: 13.5,
  fontFamily: 'inherit',
  outline: 'none',
  background: 'var(--ol-select-trigger-bg)',
  width: '100%',
  maxWidth: 360,
  transition:
    'background var(--duration-hover) var(--ease-out), border-color var(--duration-hover) var(--ease-out)',
};
