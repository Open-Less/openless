import { HoverLabelController } from './hoverIntent';

/**
 * Shared floating tooltip for clipped single-line ellipsis labels.
 * Uses the unified 500ms rest + pointer-speed check, 400ms warm cooldown,
 * 140ms/60ms fade motion, keyboard focus reveal, and Escape dismissal.
 */
export function installTruncationTooltips() {
  if (typeof document === 'undefined') return;
  let activeEl: HTMLElement | undefined;
  let bubble: HTMLDivElement | null = null;
  let hideTimer: ReturnType<typeof setTimeout> | null = null;
  const bubbleId = 'ol-truncation-tooltip';

  function ensureBubble(): HTMLDivElement {
    if (bubble) return bubble;
    const node = document.createElement('div');
    node.id = bubbleId;
    node.setAttribute('role', 'tooltip');
    node.className = 'ol-tooltip-bubble';
    node.style.position = 'fixed';
    node.style.zIndex = '10000';
    node.style.pointerEvents = 'none';
    node.style.opacity = '0';
    node.style.visibility = 'hidden';
    document.body.appendChild(node);
    bubble = node;
    return node;
  }

  function positionBubble(node: HTMLDivElement, anchor: HTMLElement) {
    const rect = anchor.getBoundingClientRect();
    const pad = 8;
    node.style.left = '0px';
    node.style.top = '0px';
    const b = node.getBoundingClientRect();
    let left = rect.left + (rect.width - b.width) / 2;
    left = Math.max(pad, Math.min(window.innerWidth - b.width - pad, left));
    let top = rect.top - b.height - 8;
    if (top < pad) top = Math.min(window.innerHeight - b.height - pad, rect.bottom + 8);
    node.style.left = `${Math.round(left)}px`;
    node.style.top = `${Math.round(top)}px`;
  }

  const controller = new HoverLabelController<string>((item) => {
    if (hideTimer !== null) {
      clearTimeout(hideTimer);
      hideTimer = null;
    }
    if (!item) {
      if (activeEl?.getAttribute('aria-describedby') === bubbleId) {
        activeEl.removeAttribute('aria-describedby');
      }
      if (bubble) {
        bubble.setAttribute('data-ending-style', '');
        bubble.style.opacity = '0';
        hideTimer = setTimeout(() => {
          hideTimer = null;
          if (bubble && !controller.getActive()) {
            bubble.style.visibility = 'hidden';
            bubble.removeAttribute('data-ending-style');
          }
        }, 65);
      }
      return;
    }
    const node = ensureBubble();
    node.removeAttribute('data-ending-style');
    if (item.instant) node.setAttribute('data-instant', '');
    else node.removeAttribute('data-instant');
    node.textContent = item.data;
    node.style.visibility = 'visible';
    positionBubble(node, item.anchor);
    if (!item.anchor.hasAttribute('aria-describedby')) {
      item.anchor.setAttribute('aria-describedby', bubbleId);
    }
    node.style.opacity = '1';
  });

  function findTruncated(target: EventTarget | null): { el: HTMLElement; text: string } | null {
    if (!(target instanceof Element)) return null;
    for (let node: Element | null = target; node; node = node.parentElement) {
      if (!(node instanceof HTMLElement)) continue;
      if (getComputedStyle(node).textOverflow !== 'ellipsis') continue;
      if (node.hasAttribute('title')) return null;
      const text = node.textContent?.trim();
      if (text && node.scrollWidth > node.clientWidth + 1) return { el: node, text };
      return null;
    }
    return null;
  }

  document.addEventListener('pointerover', (event) => {
    if (event.pointerType === 'touch') return;
    const hit = findTruncated(event.target);
    if (!hit) {
      if (activeEl && !(event.target instanceof Node && activeEl.contains(event.target))) {
        controller.leaveGroup();
        activeEl = undefined;
      }
      return;
    }
    if (activeEl === hit.el) return;
    activeEl = hit.el;
    controller.enterTrigger(
      { id: hit.text, anchor: hit.el, data: hit.text },
      { x: event.clientX, y: event.clientY },
    );
  });

  document.addEventListener('pointermove', (event) => {
    if (event.pointerType !== 'touch' && activeEl) {
      controller.recordPointerMove(event.clientX, event.clientY);
    }
  });

  document.addEventListener('pointerout', (event) => {
    if (!activeEl || !event.composedPath().includes(activeEl)) return;
    if (event.relatedTarget instanceof Node && activeEl.contains(event.relatedTarget)) return;
    controller.leaveGroup();
    activeEl = undefined;
  });

  document.addEventListener('pointerdown', () => {
    controller.dismiss();
  });

  document.addEventListener('focusin', (event) => {
    const hit = findTruncated(event.target);
    if (!hit || !hit.el.matches(':focus-visible')) return;
    activeEl = hit.el;
    controller.focusTrigger({ id: hit.text, anchor: hit.el, data: hit.text });
  });

  document.addEventListener('focusout', () => {
    if (activeEl) {
      controller.dismiss();
      activeEl = undefined;
    }
  });

  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') controller.dismiss();
  });
}
