import { useEffect, useRef, type CSSProperties } from 'react';
import { createIcon, type KubaiIconData } from 'kubai-icons/line';
import { useReducedMotion } from '../lib/motion';
import moreHorizontalIcon from 'kubai-icons/line/icons/more-horizontal';
import importIcon from 'kubai-icons/line/icons/import';
import listChecksIcon from 'kubai-icons/line/icons/list-checks';
import trashIcon from 'kubai-icons/line/icons/trash';
import plusIcon from 'kubai-icons/line/icons/plus';
import pencilIcon from 'kubai-icons/line/icons/pencil';
import xIcon from 'kubai-icons/line/icons/x';
import copyIcon from 'kubai-icons/line/icons/copy';
import clipboardCheckIcon from 'kubai-icons/line/icons/clipboard-check';

export type KubaiLineIconName =
  | 'more-horizontal'
  | 'import'
  | 'list-checks'
  | 'trash'
  | 'plus'
  | 'pencil'
  | 'x'
  | 'copy'
  | 'clipboard-check';

const LINE_ICONS: Record<KubaiLineIconName, KubaiIconData> = {
  'more-horizontal': moreHorizontalIcon,
  import: importIcon,
  'list-checks': listChecksIcon,
  trash: trashIcon,
  plus: plusIcon,
  pencil: pencilIcon,
  x: xIcon,
  copy: copyIcon,
  'clipboard-check': clipboardCheckIcon,
};

export function KubaiLineIcon({
  name,
  size = 16,
  className,
  style,
}: {
  name: KubaiLineIconName;
  size?: number;
  className?: string;
  style?: CSSProperties;
}) {
  const hostRef = useRef<HTMLSpanElement>(null);
  const reduced = useReducedMotion();

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const svg = createIcon(LINE_ICONS[name], {
      size,
      color: 'currentColor',
      strokeWidth: 1.75,
      trigger: reduced ? 'none' : 'parent',
    });
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    host.replaceChildren(svg);
    return () => {
      svg.kubai?.destroy();
      host.replaceChildren();
    };
  }, [name, size, reduced]);

  return (
    <span
      ref={hostRef}
      aria-hidden="true"
      className={className}
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        justifyContent: 'center',
        width: size,
        height: size,
        flexShrink: 0,
        lineHeight: 0,
        ...style,
      }}
    />
  );
}
