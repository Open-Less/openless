import { useRef, type ReactNode } from 'react';
import { Menu } from '@base-ui/react/menu';
import { Button } from './Button';
import { usePopupViewport } from '../layout/AppViewport';
import '../styles/select.css';

export interface ActionMenuItem {
  id: string;
  label: string;
  detail?: string;
  icon?: ReactNode;
  disabled?: boolean;
  danger?: boolean;
  dividerBefore?: boolean;
  /** Defer callback until after menu closes (useful for confirm dialogs returning focus). */
  afterClose?: boolean;
  onSelect: () => void | Promise<void>;
}

/**
 * Shared floating action menu built on the same Base UI + `.ol-select-popup`
 * surface as `Select`, ensuring unified glass backdrop, z-index, and reliable clicks.
 */
export function ActionMenu({
  ariaLabel,
  title,
  trigger,
  triggerClassName,
  disabled = false,
  items,
  align = 'end',
  side = 'bottom',
}: {
  ariaLabel: string;
  title?: string;
  trigger: ReactNode;
  triggerClassName?: string;
  disabled?: boolean;
  items: readonly ActionMenuItem[];
  align?: 'start' | 'center' | 'end';
  side?: 'top' | 'bottom';
}) {
  const { boundary, container } = usePopupViewport();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const pendingAction = useRef<(() => void | Promise<void>) | null>(null);

  return (
    <Menu.Root
      modal={false}
      onOpenChangeComplete={(open) => {
        if (open || !pendingAction.current) return;
        const action = pendingAction.current;
        pendingAction.current = null;
        triggerRef.current?.focus({ preventScroll: true });
        void action();
      }}
    >
      <Menu.Trigger
        ref={triggerRef}
        className={['ol-action-menu-trigger', triggerClassName].filter(Boolean).join(' ')}
        render={<Button variant="tertiary" size="sm" iconOnly data-ol-round disabled={disabled} />}
        aria-label={ariaLabel}
        title={title ?? ariaLabel}
      >
        {trigger}
      </Menu.Trigger>
      <Menu.Portal container={container} className="ol-popup-portal">
        <Menu.Positioner
          positionMethod="fixed"
          collisionBoundary={boundary}
          collisionPadding={8}
          collisionAvoidance={{ side: 'flip', align: 'shift', fallbackAxisSide: 'none' }}
          side={side}
          align={align}
          sideOffset={6}
          className="ol-select-positioner"
        >
          <Menu.Popup className="ol-select-popup ol-action-menu-popup">
            {items.map((item) => (
              <div key={item.id}>
                {item.dividerBefore && <div className="ol-action-menu-divider" />}
                <Menu.Item
                  nativeButton
                  render={
                    <Button
                      variant="ghost"
                      size="sm"
                      tone={item.danger ? 'danger' : undefined}
                    />
                  }
                  className="ol-action-menu-item"
                  label={item.label}
                  disabled={item.disabled}
                  onClick={() => {
                    if (item.afterClose) {
                      pendingAction.current = item.onSelect;
                    } else {
                      void item.onSelect();
                    }
                  }}
                >
                  {item.icon}
                  <span className="ol-action-menu-item-body">
                    <span className="ol-action-menu-item-label">{item.label}</span>
                    {item.detail && (
                      <span title={item.detail} className="ol-action-menu-item-detail">
                        {item.detail}
                      </span>
                    )}
                  </span>
                </Menu.Item>
              </div>
            ))}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
