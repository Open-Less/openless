import type { CSSProperties, ReactNode } from 'react';
import { Hint } from '../overlays/Tooltip';
import { HeadingText } from './HeadingText';

export function SectionTitle({
  children,
  hint,
  style,
}: {
  children: ReactNode;
  hint?: string;
  style?: CSSProperties;
}) {
  const titleStyle: CSSProperties = {
    ...style,
  };
  if (!hint) {
    return (
      <div className="ol-text-heading ol-section-title" style={titleStyle}>
        <HeadingText>{children}</HeadingText>
      </div>
    );
  }
  return (
    <div className="ol-text-heading ol-section-title" style={titleStyle}>
      <Hint content={hint}><HeadingText>{children}</HeadingText></Hint>
    </div>
  );
}
