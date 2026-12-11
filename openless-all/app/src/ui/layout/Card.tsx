import type { CSSProperties, ReactNode } from 'react';

export interface CardProps {
  children: ReactNode;
  style?: CSSProperties;
  padding?: number;
  glassy?: boolean;
  className?: string;
}

export function Card({ children, style, padding = 16, glassy = false, className }: CardProps) {
  const inset = Math.round(padding / 4) * 4;
  return (
    <div
      className={['ol-card', className].filter(Boolean).join(' ')}
      data-ol-toggle-group=""
      style={{
        background: glassy ? 'var(--ol-glass-bg)' : 'var(--ol-surface-raised)',
        backdropFilter: glassy ? 'blur(20px) saturate(160%)' : undefined,
        WebkitBackdropFilter: glassy ? 'blur(20px) saturate(160%)' : undefined,
        border: 0,
        borderRadius: 'var(--ol-corner-radius, var(--ol-card-radius))',
        '--ol-card-padding': `${inset}px`,
        padding: 'var(--ol-card-padding)',
        boxShadow: 'none',
        ...style,
      } as CSSProperties}
    >
      {children}
    </div>
  );
}
