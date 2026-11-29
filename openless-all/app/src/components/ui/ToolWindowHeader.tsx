import type { ReactNode } from 'react';
import { HeadingText } from '../../ui/layout/HeadingText';
import { X } from 'lucide-react';
import { Button } from '../../ui/controls/Button';

/** Shared chrome for native utility windows; controls never become drag targets. */
export function ToolWindowHeader({
  icon,
  title,
  description,
  onClose,
  closeLabel,
  closeDisabled = false,
  draggable = true,
}: {
  icon: ReactNode;
  title: string;
  description: ReactNode;
  onClose: () => void;
  closeLabel: string;
  closeDisabled?: boolean;
  draggable?: boolean;
}) {
  const drag = draggable ? { 'data-tauri-drag-region': true } : {};
  return (
    <header className="ol-tool-header" {...drag}>
      <div className="ol-tool-mark" aria-hidden="true" {...drag}>
        {icon}
      </div>
      <div className="ol-tool-heading" {...drag}>
        <h1 {...drag}><HeadingText>{title}</HeadingText></h1>
        <div className="ol-tool-description" {...drag}>
          {description}
        </div>
      </div>
      <Button
        variant="ghost"
        size="sm"
        iconOnly
        className="ol-tool-close"
        onClick={onClose}
        onMouseDown={(event) => {
          event.preventDefault();
          event.stopPropagation();
        }}
        disabled={closeDisabled}
        aria-label={closeLabel}
        title={closeLabel}
      >
        <X size={16} strokeWidth={1.8} />
      </Button>
    </header>
  );
}
