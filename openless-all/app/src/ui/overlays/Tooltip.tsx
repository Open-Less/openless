import {
  cloneElement,
  createContext,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type FocusEvent,
  type PointerEvent,
  type ReactElement,
  type ReactNode,
} from 'react';
import { Popover } from '@base-ui/react/popover';
import { Tooltip as BaseTooltip } from '@base-ui/react/tooltip';

import {
  HOVER_TIMING,
  HoverLabelController,
  type HoverLabelItem,
} from '../../lib/hoverIntent';
import { avoidShortLastLine } from '../../lib/popupLine';
import { usePopupViewport } from '../layout/AppViewport';

export function TooltipProvider({ children }: { children: ReactNode }) {
  return (
    <BaseTooltip.Provider
      delay={HOVER_TIMING.label.openMs}
      closeDelay={HOVER_TIMING.label.closeMs}
      timeout={HOVER_TIMING.label.cooldownMs}
    >
      {children}
    </BaseTooltip.Provider>
  );
}

type TooltipPlacement = 'right' | 'top' | 'bottom';

interface GroupPayload {
  content: ReactNode;
  placement: TooltipPlacement;
  wrap: boolean;
}

interface TooltipGroupContextValue {
  controller: HoverLabelController<GroupPayload>;
  activeId: string | null;
  popupId: string;
  defaultPlacement: TooltipPlacement;
}

const TooltipGroupContext = createContext<TooltipGroupContextValue | null>(null);

/**
 * Coordinates sibling labels (a nav rail, icon toolbar, or chart) onto one shared popup.
 * First trigger waits 500ms; once open, moving across neighbours (including gaps) swaps
 * text and anchor in place at 0ms with no flicker; leaving starts a 400ms warm window.
 */
export function TooltipGroup({
  children,
  placement = 'top',
  as = 'div',
  className,
  style,
  'data-dense': dataDense,
}: {
  children: ReactNode;
  placement?: TooltipPlacement;
  as?: 'div' | 'nav';
  className?: string;
  style?: CSSProperties;
  'data-dense'?: boolean;
}) {
  const { boundary, container } = usePopupViewport();
  const popupId = useId();
  const [active, setActive] = useState<HoverLabelItem<GroupPayload> | null>(null);
  const textRef = useRef<HTMLSpanElement>(null);
  const controller = useMemo(
    () =>
      new HoverLabelController<GroupPayload>((next) => {
        setActive(next);
      }),
    [],
  );

  useEffect(() => () => controller.dispose(), [controller]);

  useEffect(() => {
    if (!active) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') controller.dismiss();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [active, controller]);

  useLayoutEffect(() => {
    if (!active || !textRef.current) return;
    const copy = textRef.current;
    copy.style.removeProperty('width');
    avoidShortLastLine(copy);
  }, [active]);

  const contextValue = useMemo<TooltipGroupContextValue>(
    () => ({
      controller,
      activeId: active?.id ?? null,
      popupId,
      defaultPlacement: placement,
    }),
    [controller, active?.id, popupId, placement],
  );

  const Container = as;
  return (
    <TooltipGroupContext.Provider value={contextValue}>
      <Container
        className={className}
        style={style}
        data-dense={dataDense || undefined}
        onPointerMove={(event) => {
          if (event.pointerType !== 'touch') {
            controller.recordPointerMove(event.clientX, event.clientY);
          }
        }}
        onPointerLeave={(event) => {
          if (event.pointerType !== 'touch') controller.leaveGroup();
        }}
      >
        {children}
      </Container>
      {active && (
        <BaseTooltip.Root
          open
          disableHoverablePopup
          onOpenChange={(next) => {
            if (!next) controller.dismiss();
          }}
        >
          <BaseTooltip.Portal container={container} className="ol-popup-portal">
            <BaseTooltip.Positioner
              anchor={active.anchor}
              className="ol-tooltip-positioner"
              positionMethod="fixed"
              collisionBoundary={boundary}
              side={active.data.placement}
              sideOffset={8}
              collisionPadding={8}
            >
              <BaseTooltip.Popup
                id={popupId}
                role="tooltip"
                className="ol-tooltip-bubble"
                data-wrap={active.data.wrap || undefined}
                data-instant={active.instant ? '' : undefined}
              >
                {typeof active.data.content === 'string' ? (
                  <span ref={textRef} className="ol-popup-copy">
                    {active.data.content}
                  </span>
                ) : (
                  active.data.content
                )}
              </BaseTooltip.Popup>
            </BaseTooltip.Positioner>
          </BaseTooltip.Portal>
        </BaseTooltip.Root>
      )}
    </TooltipGroupContext.Provider>
  );
}

interface TooltipProps {
  content: ReactNode;
  placement?: TooltipPlacement;
  wrap?: boolean;
  focusable?: boolean;
  children?: ReactNode;
  id?: string;
  className?: string;
  trigger?: ReactElement;
}

/** Base UI owns focus, Escape, outside dismissal, collision handling and portal lifetime. */
export function Tooltip({
  content,
  placement = 'right',
  wrap = false,
  focusable = false,
  children,
  id,
  className,
  trigger,
}: TooltipProps) {
  const group = useContext(TooltipGroupContext);
  if (group && !focusable) {
    return (
      <GroupedTooltip
        group={group}
        content={content}
        placement={placement}
        wrap={wrap}
        id={id}
        className={className}
        trigger={trigger}
      >
        {children}
      </GroupedTooltip>
    );
  }
  return (
    <StandaloneTooltip
      content={content}
      placement={placement}
      wrap={wrap}
      focusable={focusable}
      id={id}
      className={className}
      trigger={trigger}
    >
      {children}
    </StandaloneTooltip>
  );
}

function GroupedTooltip({
  group,
  content,
  placement,
  wrap,
  children,
  id,
  className,
  trigger,
}: {
  group: TooltipGroupContextValue;
  content: ReactNode;
  placement: TooltipPlacement;
  wrap: boolean;
  children?: ReactNode;
  id?: string;
  className?: string;
  trigger?: ReactElement;
}) {
  const generatedId = useId();
  const itemId = id ?? generatedId;
  const active = group.activeId === itemId;
  const side = placement ?? group.defaultPlacement;

  useEffect(() => {
    return () => {
      group.controller.leaveTrigger(itemId);
      group.controller.blurTrigger(itemId);
    };
  }, [group.controller, itemId]);

  const handlers = {
    'aria-describedby': active ? group.popupId : undefined,
    onPointerEnter: (event: PointerEvent<HTMLElement>) => {
      if (event.pointerType === 'touch') return;
      group.controller.enterTrigger(
        { id: itemId, anchor: event.currentTarget, data: { content, placement: side, wrap } },
        { x: event.clientX, y: event.clientY },
      );
    },
    onPointerLeave: (event: PointerEvent<HTMLElement>) => {
      if (event.pointerType === 'touch') return;
      group.controller.leaveTrigger(itemId);
    },
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      if (event.pointerType === 'touch') return;
      group.controller.pressTrigger(itemId);
    },
    onFocus: (event: FocusEvent<HTMLElement>) => {
      if (event.currentTarget.matches(':focus-visible')) {
        group.controller.focusTrigger({
          id: itemId,
          anchor: event.currentTarget,
          data: { content, placement: side, wrap },
        });
      }
    },
    onBlur: () => {
      group.controller.blurTrigger(itemId);
    },
  };

  if (trigger) {
    const props = trigger.props as Record<string, unknown>;
    const mergeHandler = <E,>(existing: unknown, ours: (event: E) => void) => (event: E) => {
      if (typeof existing === 'function') (existing as (e: E) => void)(event);
      ours(event);
    };
    const mergedClass = [props.className as string | undefined, className]
      .filter(Boolean)
      .join(' ');
    const existingDescribedBy = props['aria-describedby'] as string | undefined;
    const mergedDescribedBy = [existingDescribedBy, handlers['aria-describedby']]
      .filter(Boolean)
      .join(' ');
    return cloneElement(
      trigger,
      {
        id: (props.id as string | undefined) ?? id,
        className: mergedClass || undefined,
        'aria-describedby': mergedDescribedBy || undefined,
        onPointerEnter: mergeHandler(props.onPointerEnter, handlers.onPointerEnter),
        onPointerLeave: mergeHandler(props.onPointerLeave, handlers.onPointerLeave),
        onPointerDown: mergeHandler(props.onPointerDown, handlers.onPointerDown),
        onFocus: mergeHandler(props.onFocus, handlers.onFocus),
        onBlur: mergeHandler(props.onBlur, handlers.onBlur),
      },
      children !== undefined ? children : (props.children as ReactNode),
    );
  }

  return (
    <span
      id={id}
      className={['ol-tooltip-anchor', className].filter(Boolean).join(' ')}
      {...handlers}
    >
      {children}
    </span>
  );
}

function StandaloneTooltip({
  content,
  placement = 'right',
  wrap = false,
  focusable = false,
  children,
  id,
  className,
  trigger,
}: TooltipProps) {
  const { boundary, container } = usePopupViewport();
  const generatedId = useId();
  const triggerId = id ?? generatedId;
  const [open, setOpen] = useState(false);
  const explicitOpen = useRef(false);
  const suppressedUntilLeave = useRef(false);
  const text = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    if (!open || !text.current) return;
    const copy = text.current;
    copy.style.removeProperty('width');
    avoidShortLastLine(copy);
  }, [content, open]);
  return (
    <BaseTooltip.Root
      open={open}
      triggerId={triggerId}
      disableHoverablePopup
      onOpenChange={(next, details) => {
        if (next && details.reason === 'trigger-hover' && suppressedUntilLeave.current) {
          details.cancel();
          return;
        }
        // A tap/keyboard focus isn't a hover. Synthetic mouse-leave events must not
        // immediately dismiss it; outside press, blur and Escape still do.
        if (!next && details.reason === 'trigger-hover' && explicitOpen.current) {
          details.cancel();
          return;
        }
        if (!next) explicitOpen.current = false;
        setOpen(next);
      }}
    >
      <BaseTooltip.Trigger
        id={triggerId}
        tabIndex={focusable ? 0 : undefined}
        aria-describedby={open ? `${generatedId}-description` : undefined}
        render={trigger ?? (focusable ? <button type="button" /> : <span />)}
        className={['ol-tooltip-anchor', className].filter(Boolean).join(' ')}
        closeOnClick={!focusable}
        onPointerDown={
          !focusable
            ? (event) => {
                if (event.pointerType === 'touch') return;
                suppressedUntilLeave.current = true;
                setOpen(false);
              }
            : undefined
        }
        onPointerLeave={() => {
          suppressedUntilLeave.current = false;
        }}
        // A real button makes explanatory text available to touch and keyboard users, too.
        onClick={
          focusable
            ? () => {
                explicitOpen.current = true;
                setOpen(true);
              }
            : undefined
        }
        onBlur={() => {
          explicitOpen.current = false;
        }}
        onFocus={
          focusable
            ? (event) => {
                // Re-entering by keyboard should work even after Escape dismissed a hover-only hint.
                if (event.currentTarget.matches(':focus-visible')) {
                  explicitOpen.current = true;
                  setOpen(true);
                }
              }
            : undefined
        }
      >
        {children}
      </BaseTooltip.Trigger>
      <BaseTooltip.Portal container={container} className="ol-popup-portal">
        <BaseTooltip.Positioner
          className="ol-tooltip-positioner"
          positionMethod="fixed"
          collisionBoundary={boundary}
          side={placement}
          sideOffset={8}
          collisionPadding={8}
        >
          <BaseTooltip.Popup
            id={`${generatedId}-description`}
            role="tooltip"
            className="ol-tooltip-bubble"
            data-wrap={wrap || undefined}
          >
            {typeof content === 'string' ? (
              <span ref={text} className="ol-popup-copy">
                {content}
              </span>
            ) : (
              content
            )}
          </BaseTooltip.Popup>
        </BaseTooltip.Positioner>
      </BaseTooltip.Portal>
    </BaseTooltip.Root>
  );
}

/** The shared explanatory-label pattern: dotted words, no extra help icon. */
export function Hint({
  children,
  content,
  id,
}: {
  children: ReactNode;
  content: ReactNode;
  id?: string;
}) {
  return (
    <Tooltip id={id} content={content} placement="right" wrap focusable className="ol-hint-trigger">
      {children}
    </Tooltip>
  );
}

/** Click-only explanatory popover for multi-paragraph notes that should never open on hover. */
export function HintPopover({
  children,
  content,
  id,
}: {
  children: ReactNode;
  content: ReactNode;
  id?: string;
}) {
  const { boundary, container } = usePopupViewport();
  return (
    <Popover.Root>
      <Popover.Trigger
        id={id}
        render={<button type="button" />}
        className="ol-hint-trigger"
      >
        {children}
      </Popover.Trigger>
      <Popover.Portal container={container} className="ol-popup-portal">
        <Popover.Positioner
          className="ol-tooltip-positioner"
          positionMethod="fixed"
          collisionBoundary={boundary}
          side="right"
          sideOffset={8}
          collisionPadding={8}
        >
          <Popover.Popup className="ol-tooltip-bubble ol-hint-popover" data-wrap>
            {content}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
