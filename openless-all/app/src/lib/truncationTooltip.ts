import { HoverLabelController } from './hoverIntent';

/** Install shared floating tooltips for clipped single-line ellipsis labels. */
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

  function isTruncatedElement(node: HTMLElement): boolean {
    if (node.hasAttribute('title')) return false;
    const style = getComputedStyle(node);
    if (style.textOverflow === 'ellipsis' && node.scrollWidth > node.clientWidth + 1) {
      return true;
    }
    const clamp = style.getPropertyValue('-webkit-line-clamp') || style.getPropertyValue('line-clamp');
    if (clamp && clamp !== 'none' && clamp !== '0' && node.scrollHeight > node.clientHeight + 1) {
      return true;
    }
    return false;
  }

  function findTruncated(
    target: EventTarget | null,
    includeDescendants = false,
  ): { el: HTMLElement; text: string } | null {
    if (!(target instanceof Element)) return null;
    for (let node: Element | null = target; node; node = node.parentElement) {
      if (!(node instanceof HTMLElement)) continue;
      if (isTruncatedElement(node)) {
        const text = node.textContent?.trim();
        return text ? { el: node, text } : null;
      }
      if (getComputedStyle(node).textOverflow === 'ellipsis') return null;
    }
    if (includeDescendants && target instanceof HTMLElement) {
      for (const child of target.querySelectorAll<HTMLElement>('*')) {
        if (isTruncatedElement(child)) {
          const text = child.textContent?.trim();
          if (text) return { el: child, text };
        }
      }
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
    const focusTarget = event.target instanceof HTMLElement ? event.target : null;
    if (!focusTarget || !focusTarget.matches(':focus-visible')) return;
    const hit = findTruncated(focusTarget, true);
    if (!hit) return;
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
