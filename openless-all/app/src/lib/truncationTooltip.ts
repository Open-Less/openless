/** Native hover tooltips for existing single-line ellipses, including flex labels. */
export function installTruncationTooltips() {
  let active: HTMLElement | undefined;
  let generated: string | undefined;

  function clear() {
    if (generated !== undefined && active?.title === generated) active.removeAttribute('title');
    active = undefined;
    generated = undefined;
  }

  function update() {
    if (!active) return;
    // An explicit title (for example, a separate shortcut or status explanation) wins.
    if (active.hasAttribute('title') && (generated === undefined || active.title !== generated)) return;
    const fullText = active.textContent?.trim();
    if (fullText && active.scrollWidth > active.clientWidth) {
      generated = fullText;
      if (active.title !== fullText) active.title = fullText;
    } else if (generated !== undefined) {
      active.removeAttribute('title');
      generated = undefined;
    }
  }

  const observer = typeof ResizeObserver === 'undefined' ? undefined : new ResizeObserver(update);

  document.addEventListener('pointerover', (event) => {
    if (event.pointerType === 'touch' || !(event.target instanceof Element)) return;
    if (active?.contains(event.target)) return;
    for (let node: Element | null = event.target; node; node = node.parentElement) {
      if (!(node instanceof HTMLElement) || getComputedStyle(node).textOverflow !== 'ellipsis') continue;
      observer?.disconnect();
      clear();
      active = node;
      update();
      observer?.observe(active);
      break;
    }
  });

  document.addEventListener('pointerout', (event) => {
    if (!active || !event.composedPath().includes(active)) return;
    if (event.relatedTarget instanceof Node && active.contains(event.relatedTarget)) return;
    observer?.disconnect();
    clear();
  });
}
