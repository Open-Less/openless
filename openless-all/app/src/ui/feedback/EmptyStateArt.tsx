import { useEffect, useId, useRef } from 'react';
import { createIcon, type KubaiIconData } from 'kubai-icons/duotone';
import micIcon from 'kubai-icons/duotone/icons/mic';
import heartIcon from 'kubai-icons/duotone/icons/heart';
import sparklesIcon from 'kubai-icons/duotone/icons/sparkles';
import cloudUploadIcon from 'kubai-icons/duotone/icons/cloud-upload';
import folderPlusIcon from 'kubai-icons/duotone/icons/folder-plus';
import hardDriveIcon from 'kubai-icons/duotone/icons/hard-drive';
import chartBarIcon from 'kubai-icons/duotone/icons/chart-bar';
import layersIcon from 'kubai-icons/duotone/icons/layers';
import circleCheckIcon from 'kubai-icons/duotone/icons/circle-check';
import circleAlertIcon from 'kubai-icons/duotone/icons/circle-alert';
import wifiOffIcon from 'kubai-icons/duotone/icons/wifi-off';
import lockIcon from 'kubai-icons/duotone/icons/lock';
import cpuIcon from 'kubai-icons/duotone/icons/cpu';
import arrowLeftRightIcon from 'kubai-icons/duotone/icons/arrow-left-right';
import appWindowIcon from 'kubai-icons/duotone/icons/app-window';
import searchIcon from 'kubai-icons/duotone/icons/search';
import slidersIcon from 'kubai-icons/duotone/icons/sliders';
import fileTextIcon from 'kubai-icons/duotone/icons/file-text';

export type EmptyDuotoneIconName =
  | 'mic'
  | 'heart'
  | 'sparkles'
  | 'cloud-upload'
  | 'folder-plus'
  | 'hard-drive'
  | 'chart-bar'
  | 'layers'
  | 'circle-check'
  | 'circle-alert'
  | 'wifi-off'
  | 'lock'
  | 'cpu'
  | 'arrow-left-right'
  | 'app-window'
  | 'search'
  | 'sliders'
  | 'file-text';

const DUOTONE_ICONS: Record<EmptyDuotoneIconName, KubaiIconData> = {
  mic: micIcon,
  heart: heartIcon,
  sparkles: sparklesIcon,
  'cloud-upload': cloudUploadIcon,
  'folder-plus': folderPlusIcon,
  'hard-drive': hardDriveIcon,
  'chart-bar': chartBarIcon,
  layers: layersIcon,
  'circle-check': circleCheckIcon,
  'circle-alert': circleAlertIcon,
  'wifi-off': wifiOffIcon,
  lock: lockIcon,
  cpu: cpuIcon,
  'arrow-left-right': arrowLeftRightIcon,
  'app-window': appWindowIcon,
  search: searchIcon,
  sliders: slidersIcon,
  'file-text': fileTextIcon,
};

export type DuotoneTone = 'accent' | 'neutral' | 'error';

export function DuotoneIcon({
  name,
  size = 22,
  tone = 'accent',
  className,
}: {
  name: EmptyDuotoneIconName;
  size?: number;
  tone?: DuotoneTone;
  className?: string;
}) {
  const hostRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const iconData = DUOTONE_ICONS[name];
    const svg = createIcon(iconData, {
      size,
      color: 'currentColor',
      trigger: 'hover',
    });
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    host.replaceChildren(svg);
    return () => {
      svg.kubai?.destroy();
      host.replaceChildren();
    };
  }, [name, size]);

  return (
    <span
      ref={hostRef}
      aria-hidden="true"
      className={['ol-empty-duotone', className].filter(Boolean).join(' ')}
      data-tone={tone}
      style={{ width: size, height: size }}
    />
  );
}

export type EmptyWireframeName =
  | 'history-list'
  | 'history-detail'
  | 'vocab-grid'
  | 'local-models'
  | 'voice-edit'
  | 'locked-packs'
  | 'no-results';

/**
 * Quiet-slate miniature wireframes for page-sized empty states.
 * All surfaces, lines, text placeholders, and accents read CSS tokens so
 * light and dark themes stay harmonious without separate asset files.
 */
export function EmptyWireframe({ name }: { name: EmptyWireframeName }) {
  const rawId = useId();
  const shadowId = `ol-ew-shadow-${rawId.replace(/[^a-zA-Z0-9_-]/g, '')}`;

  if (name === 'no-results') {
    return (
      <svg
        className="ol-empty-wireframe"
        width="80"
        height="60"
        viewBox="0 0 80 60"
        fill="none"
        aria-hidden="true"
        focusable="false"
      >
        <defs>
          <filter id={shadowId} x="-12%" y="-12%" width="124%" height="132%">
            <feGaussianBlur in="SourceAlpha" stdDeviation="2" />
            <feOffset dy="2" />
            <feComponentTransfer>
              <feFuncA type="linear" slope="0.14" />
            </feComponentTransfer>
            <feMerge>
              <feMergeNode />
              <feMergeNode in="SourceGraphic" />
            </feMerge>
          </filter>
        </defs>
        <g filter={`url(#${shadowId})`}>
          <rect
            x="6"
            y="6"
            width="68"
            height="18"
            rx="6"
            fill="var(--ol-surface)"
            stroke="var(--ol-line-strong)"
            strokeWidth="1"
          />
          <circle cx="16" cy="15" r="3.5" stroke="var(--ol-empty-accent)" strokeWidth="1.25" />
          <path d="M18.6 17.6L21 20" stroke="var(--ol-empty-accent)" strokeWidth="1.25" strokeLinecap="round" />
          <rect x="26" y="13.5" width="26" height="3" rx="1.5" fill="var(--ol-ink-5)" />
        </g>
        <rect
          x="10"
          y="31"
          width="60"
          height="21"
          rx="6"
          fill="var(--ol-surface-2)"
          stroke="var(--ol-line)"
          strokeWidth="1"
          strokeDasharray="3 3"
        />
        <rect x="19" y="39" width="24" height="3" rx="1.5" fill="var(--ol-line-strong)" />
        <rect x="19" y="45" width="14" height="2.5" rx="1.25" fill="var(--ol-line)" />
      </svg>
    );
  }

  return (
    <svg
      className="ol-empty-wireframe"
      width="120"
      height="90"
      viewBox="0 0 120 90"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      <defs>
        <filter id={shadowId} x="-12%" y="-12%" width="124%" height="132%">
          <feGaussianBlur in="SourceAlpha" stdDeviation="2.5" />
          <feOffset dy="2.5" />
          <feComponentTransfer>
            <feFuncA type="linear" slope="0.14" />
          </feComponentTransfer>
          <feMerge>
            <feMergeNode />
            <feMergeNode in="SourceGraphic" />
          </feMerge>
        </filter>
      </defs>

      {name === 'history-list' && (
        <g filter={`url(#${shadowId})`}>
          <rect x="10" y="10" width="100" height="70" rx="12" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="18" y="20" width="46" height="4" rx="2" fill="var(--ol-ink-5)" />
          <rect x="18" y="28" width="28" height="3" rx="1.5" fill="var(--ol-line)" />
          <line x1="18" y1="38" x2="102" y2="38" stroke="var(--ol-line-soft)" strokeWidth="1" />
          <rect x="18" y="45" width="54" height="4" rx="2" fill="var(--ol-ink-5)" />
          <rect x="18" y="53" width="34" height="3" rx="1.5" fill="var(--ol-line)" />
          <line x1="18" y1="63" x2="102" y2="63" stroke="var(--ol-line-soft)" strokeWidth="1" />
          <rect x="18" y="69" width="38" height="3" rx="1.5" fill="var(--ol-line)" />
          <circle cx="94" cy="64" r="11" fill="var(--ol-empty-accent)" />
          <rect x="91.5" y="58.5" width="5" height="7.5" rx="2.5" fill="var(--ol-surface)" />
          <path d="M89.5 64.5a4.5 4.5 0 0 0 9 0" stroke="var(--ol-surface)" strokeWidth="1.3" strokeLinecap="round" />
        </g>
      )}

      {name === 'history-detail' && (
        <g filter={`url(#${shadowId})`}>
          <rect x="8" y="10" width="104" height="70" rx="12" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <line x1="42" y1="10" x2="42" y2="80" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="15" y="20" width="20" height="4" rx="2" fill="var(--ol-ink-5)" />
          <rect x="15" y="30" width="16" height="3" rx="1.5" fill="var(--ol-line)" />
          <rect x="15" y="42" width="20" height="4" rx="2" fill="var(--ol-line)" />
          <rect x="15" y="52" width="14" height="3" rx="1.5" fill="var(--ol-line-soft)" />
          <rect x="52" y="22" width="44" height="4.5" rx="2.25" fill="var(--ol-ink-5)" />
          <rect x="52" y="33" width="50" height="3.5" rx="1.75" fill="var(--ol-line)" />
          <rect x="52" y="41" width="42" height="3.5" rx="1.75" fill="var(--ol-line)" />
          <rect x="52" y="54" width="50" height="14" rx="6" fill="var(--ol-surface-2)" stroke="var(--ol-line)" strokeWidth="1" />
        </g>
      )}

      {name === 'vocab-grid' && (
        <g filter={`url(#${shadowId})`}>
          <rect x="10" y="12" width="46" height="30" rx="9" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="18" y="21" width="24" height="4" rx="2" fill="var(--ol-ink-5)" />
          <rect x="18" y="29" width="16" height="3" rx="1.5" fill="var(--ol-line)" />

          <rect x="64" y="12" width="46" height="30" rx="9" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="72" y="21" width="22" height="4" rx="2" fill="var(--ol-ink-5)" />
          <rect x="72" y="29" width="14" height="3" rx="1.5" fill="var(--ol-line)" />

          <rect x="10" y="48" width="46" height="30" rx="9" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="18" y="57" width="26" height="4" rx="2" fill="var(--ol-ink-5)" />
          <rect x="18" y="65" width="18" height="3" rx="1.5" fill="var(--ol-line)" />

          <rect x="64" y="48" width="46" height="30" rx="9" fill="var(--ol-surface-2)" stroke="var(--ol-empty-accent)" strokeWidth="1.2" strokeDasharray="3.5 3" />
          <path d="M87 58v10M82 63h10" stroke="var(--ol-empty-accent)" strokeWidth="1.75" strokeLinecap="round" />
        </g>
      )}

      {name === 'local-models' && (
        <g filter={`url(#${shadowId})`}>
          <rect x="12" y="12" width="96" height="66" rx="12" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="22" y="23" width="42" height="5" rx="2.5" fill="var(--ol-ink-5)" />
          <rect x="22" y="33" width="58" height="3.5" rx="1.75" fill="var(--ol-line)" />
          <rect x="22" y="44" width="76" height="22" rx="7" fill="var(--ol-surface-2)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="30" y="53" width="32" height="4" rx="2" fill="var(--ol-line-strong)" />
          <circle cx="88" cy="28" r="11" fill="var(--ol-empty-accent)" />
          <path d="M88 23.5v7.5m0 0-3-3m3 3 3-3M84.5 33h7" stroke="var(--ol-surface)" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
        </g>
      )}

      {name === 'voice-edit' && (
        <g filter={`url(#${shadowId})`}>
          <rect x="10" y="10" width="100" height="70" rx="12" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="20" y="21" width="52" height="4" rx="2" fill="var(--ol-line-strong)" />
          <rect x="20" y="30" width="72" height="3.5" rx="1.75" fill="var(--ol-line)" />
          <rect x="20" y="42" width="66" height="18" rx="6" fill="var(--ol-surface-2)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="27" y="49" width="42" height="4" rx="2" fill="var(--ol-empty-accent)" opacity="0.55" />
          <circle cx="94" cy="64" r="11" fill="var(--ol-empty-accent)" />
          <rect x="91.5" y="58.5" width="5" height="7.5" rx="2.5" fill="var(--ol-surface)" />
          <path d="M89.5 64.5a4.5 4.5 0 0 0 9 0" stroke="var(--ol-surface)" strokeWidth="1.3" strokeLinecap="round" />
        </g>
      )}

      {name === 'locked-packs' && (
        <g filter={`url(#${shadowId})`}>
          <rect x="12" y="14" width="96" height="62" rx="12" fill="var(--ol-surface)" stroke="var(--ol-line)" strokeWidth="1" />
          <rect x="22" y="25" width="38" height="4.5" rx="2.25" fill="var(--ol-ink-5)" />
          <rect x="22" y="35" width="52" height="3.5" rx="1.75" fill="var(--ol-line)" />
          <rect x="22" y="46" width="44" height="16" rx="6" fill="var(--ol-surface-2)" stroke="var(--ol-line)" strokeWidth="1" />
          <circle cx="92" cy="58" r="12" fill="var(--ol-surface-2)" stroke="var(--ol-line-strong)" strokeWidth="1.1" />
          <rect x="87.5" y="57" width="9" height="7" rx="2" fill="var(--ol-ink-4)" />
          <path d="M89.5 57v-2a2.5 2.5 0 0 1 5 0v2" stroke="var(--ol-ink-4)" strokeWidth="1.4" strokeLinecap="round" />
        </g>
      )}
    </svg>
  );
}
