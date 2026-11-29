import {
  useLayoutEffect,
  useRef,
  type PointerEvent as ReactPointerEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react';
import { flushSync } from 'react-dom';

export function insertionSlot(top: number, slots: number[]) {
  const next = slots.findIndex((value, index) => index > 0 && top < (slots[index - 1] + value) / 2);
  return next < 0 ? slots.length - 1 : next - 1;
}

/** Exact overdamped step. Delayed frames consume real elapsed time. */
export function advanceReorderSpring(
  position: number,
  velocity: number,
  target: number,
  dt: number,
): [number, number] {
  if (dt <= 0) return [position, velocity];
  const offset = position - target;
  const a = (velocity + 24 * offset) / 4;
  const b = offset - a;
  const slow = a * Math.exp(-20 * dt);
  const fast = b * Math.exp(-24 * dt);
  return [target + slow + fast, -20 * slow - 24 * fast];
}

export function reorderRipple(index: number, slot: number) {
  const distance = index < slot ? slot - index - 1 : index - slot;
  return { offset: (index < slot ? -8 : 8) * 0.7 ** distance, delay: 24 * distance };
}

// Damping ratio .81 gives a small overshoot and settles in about a quarter second.
function rippleProgress(seconds: number) {
  return 1 - Math.exp(-18 * seconds) * (Math.cos(13 * seconds) + (18 / 13) * Math.sin(13 * seconds));
}

function translate(x: number, y: number, scale = 1) {
  return `translate3d(${x}px, ${y}px, 0) scale(${scale})`;
}

function scrollContainer(element: HTMLElement) {
  let parent = element.parentElement;
  while (parent && !/auto|scroll/.test(getComputedStyle(parent).overflowY)) parent = parent.parentElement;
  return parent;
}

function moveItem<T>(items: T[], from: number, to: number) {
  const next = items.slice();
  next.splice(to, 0, next.splice(from, 1)[0]);
  return next;
}

const motionReduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

export function useSpringReorder<T extends { id: string }>(
  items: T[],
  commit: (next: T[]) => void,
  canCross?: (item: T, neighbor: T) => boolean,
) {
  const rows = useRef(new Map<string, HTMLDivElement>());
  const list = useRef<HTMLDivElement>(null);
  const current = useRef({ items, commit, canCross });
  current.current = { items, commit, canCross };
  const cleanup = useRef<(() => void) | null>(null);
  const keyboardMotion = useRef(new Map<HTMLElement, Animation>());

  // A refresh invalidates the gesture snapshot, so it cannot overwrite newer data.
  useLayoutEffect(() => () => cleanup.current?.(), [items]);
  useLayoutEffect(() => () => {
    for (const animation of keyboardMotion.current.values()) animation.cancel();
    keyboardMotion.current.clear();
  }, []);

  const onPointerDown = (event: ReactPointerEvent<HTMLElement>, id: string) => {
    if (event.button !== 0 || !event.isPrimary || cleanup.current) return;
    const container = list.current;
    const original = current.current.items;
    const origin = original.findIndex((item) => item.id === id);
    if (!container || origin === -1) return;
    const permitted = current.current.canCross;
    let first = origin;
    let last = origin;
    while (first > 0 && (permitted?.(original[origin], original[first - 1]) ?? true)) first--;
    while (last < original.length - 1 && (permitted?.(original[origin], original[last + 1]) ?? true)) last++;
    if (first === last) return;

    const elements = original.map((item) => rows.current.get(item.id));
    if (elements.some((element) => !element)) return;
    event.preventDefault();
    event.stopPropagation();
    const handle = event.currentTarget;
    handle.focus({ preventScroll: true });
    const pointerId = event.pointerId;
    handle.setPointerCapture(pointerId);
    for (const animation of keyboardMotion.current.values()) animation.cancel();
    keyboardMotion.current.clear();

    const rect = container.getBoundingClientRect();
    const scale = rect.width / container.offsetWidth || 1;
    const gap = parseFloat(getComputedStyle(container).rowGap) || 0;
    const reduced = motionReduced();
    const poses = elements.map((element) => {
      const row = element!;
      const bounds = row.getBoundingClientRect();
      const y = (bounds.top - rect.top) / scale;
      const properties = ['position', 'top', 'left', 'width', 'transition', 'transform'] as const;
      const saved = properties.map((property) => row.style[property]);
      return {
        row, y, initial: y, x: (bounds.left - rect.left) / scale,
        height: bounds.height / scale, width: bounds.width / scale, velocity: 0,
        ripple: 0, rippleFrom: 0, rippleTo: 0, rippleStart: 0,
        restore: () => properties.forEach((property, index) => { row.style[property] = saved[index]; }),
      };
    });
    const active = poses[origin];
    const others = poses.filter((pose) => pose !== active);
    const slots = [poses[0].initial];
    for (const pose of others) slots.push(slots.at(-1)! + pose.height + gap);
    const grabY = (event.clientY - rect.top) / scale - active.y;
    const grabX = event.clientX;
    const scrollParent = scrollContainer(container);
    const height = container.style.height;
    const position = container.style.position;
    container.style.position = 'relative';
    if (!reduced) container.style.height = `${container.offsetHeight}px`;
    const hint = document.createElement('div');
    hint.className = 'ol-reorder-line';
    hint.setAttribute('aria-hidden', 'true');
    container.append(hint);
    // Establish the hidden line before a fast pointer movement reveals it.
    getComputedStyle(hint, '::before').opacity;

    const oldCursor = document.body.style.cursor;
    document.body.style.cursor = 'grabbing';
    for (const pose of poses) {
      if (!reduced) Object.assign(pose.row.style, {
        position: 'absolute', top: '0', left: `${pose.x}px`, width: `${pose.width}px`,
        transition: 'none', transform: translate(0, pose.y),
      });
      pose.row.dataset.reordering = reduced ? 'still' : pose === active ? 'active' : 'sibling';
    }

    let pointer = { x: event.clientX, y: event.clientY };
    let slot = origin;
    let destination = origin;
    let releaseAt: number | undefined;
    let frame = 0;
    let previous = performance.now();
    const started = previous;
    let liftAtRelease = 0;
    let activeX = 0;
    let velocityX = 0;
    let cursorY = active.y;
    const destinationFor = (y: number) => Math.max(first, Math.min(last, insertionSlot(y, slots)));
    const topFor = (y: number) => (y - container.getBoundingClientRect().top) / scale - grabY;
    const updateHint = (visible: boolean) => {
      if (visible && slot !== origin) {
        const row = poses[slot];
        const y = reduced
          ? row.initial + (slot > origin ? row.height + gap / 2 : -gap / 2)
          : slots[slot] - gap / 2;
        if (hint.hasAttribute('data-visible')) hint.dataset.glide = '';
        hint.style.transform = `translateY(${y}px)`;
        hint.dataset.visible = '';
      } else {
        delete hint.dataset.visible;
        delete hint.dataset.glide;
      }
    };
    const setSlot = (next: number, now: number) => {
      slot = next;
      others.forEach((pose, index) => {
        const wave = reorderRipple(index, slot);
        pose.rippleFrom = pose.ripple;
        pose.rippleTo = slot === origin || releaseAt !== undefined ? 0 : wave.offset;
        pose.rippleStart = now + (pose.rippleTo ? wave.delay : 0);
      });
    };
    const withinList = ({ x, y }: typeof pointer) => {
      const bounds = container.getBoundingClientRect();
      const clip = scrollParent?.getBoundingClientRect() ?? bounds;
      return x >= Math.max(0, bounds.left, clip.left) && x <= Math.min(innerWidth, bounds.right, clip.right)
        && y >= Math.max(0, bounds.top, clip.top) && y <= Math.min(innerHeight, bounds.bottom, clip.bottom);
    };
    const finish = () => {
      cleanup.current?.();
      if (destination === origin || current.current.items !== original) return;
      flushSync(() => current.current.commit(moveItem(original, origin, destination)));
      if (handle.isConnected) handle.focus({ preventScroll: true });
    };
    const liftAt = (now: number) => {
      const progress = Math.min(1, (now - started) / 170);
      const tail = progress - 1;
      return 1 + 1.28 * tail ** 3 + 0.28 * tail ** 2;
    };
    const tick = (now: number) => {
      const dt = Math.max(0, (now - previous) / 1000);
      previous = now;
      if (releaseAt === undefined) {
        if (scrollParent) {
          const bounds = scrollParent.getBoundingClientRect();
          if (pointer.x >= bounds.left && pointer.x <= bounds.right && pointer.y >= bounds.top && pointer.y <= bounds.bottom) {
            const speed = Math.max(0, 40 - (bounds.bottom - pointer.y)) - Math.max(0, 40 - (pointer.y - bounds.top));
            scrollParent.scrollTop += (speed / 40) * Math.min(dt, 0.032) * 480;
          }
        }
        const top = topFor(pointer.y);
        const inside = withinList(pointer);
        const next = inside ? destinationFor(top) : origin;
        if (next !== slot) setSlot(next, now);
        updateHint(inside);
        if (!reduced) {
          const lift = liftAt(now);
          activeX = (pointer.x - grabX) / scale + Math.min(56, active.width * 0.13) * lift;
          cursorY += (top - cursorY) * (1 - Math.exp(-45 * dt));
          active.y = cursorY;
          active.row.style.transform = translate(activeX, active.y, 1 - 0.1 * lift);
        }
      }
      if (!reduced) {
        others.forEach((pose, index) => {
          // Close the original slot by laying out the compact stack with transforms.
          const target = releaseAt !== undefined && index >= destination ? slots[index] + active.height + gap : slots[index];
          [pose.y, pose.velocity] = advanceReorderSpring(pose.y, pose.velocity, target, dt);
          const elapsed = Math.max(0, (now - pose.rippleStart) / 1000);
          pose.ripple = pose.rippleFrom + (pose.rippleTo - pose.rippleFrom) * rippleProgress(elapsed);
          pose.row.style.transform = translate(0, pose.y + pose.ripple);
        });
      }
      if (releaseAt !== undefined) {
        if (reduced || now - releaseAt >= 330) {
          finish();
          return;
        }
        const elapsed = Math.max(0, (now - releaseAt) / 1000);
        const lift = liftAtRelease * (1 - rippleProgress(elapsed));
        [active.y, active.velocity] = advanceReorderSpring(active.y, active.velocity, slots[destination], dt);
        [activeX, velocityX] = advanceReorderSpring(activeX, velocityX, 0, dt);
        active.row.style.transform = translate(activeX, active.y, 1 - 0.1 * lift);
      }
      frame = requestAnimationFrame(tick);
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId === pointerId) pointer = { x: next.clientX, y: next.clientY };
    };
    const release = (nextSlot: number) => {
      if (releaseAt !== undefined) return;
      destination = nextSlot;
      releaseAt = performance.now();
      liftAtRelease = liftAt(releaseAt);
      setSlot(nextSlot, releaseAt);
      delete hint.dataset.visible;
      document.body.style.cursor = oldCursor;
      if (reduced) finish();
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      release(withinList({ x: next.clientX, y: next.clientY }) ? destinationFor(topFor(next.clientY)) : origin);
    };
    const cancel = () => release(origin);
    const pointerCancel = (next: PointerEvent) => {
      if (next.pointerId === pointerId) cancel();
    };
    const key = (next: KeyboardEvent) => {
      if (next.key !== 'Escape') return;
      next.preventDefault();
      next.stopPropagation();
      cancel();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', pointerCancel);
    window.addEventListener('blur', cancel);
    window.addEventListener('keydown', key, true);
    handle.addEventListener('lostpointercapture', pointerCancel);
    cleanup.current = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', pointerCancel);
      window.removeEventListener('blur', cancel);
      window.removeEventListener('keydown', key, true);
      handle.removeEventListener('lostpointercapture', pointerCancel);
      if (handle.hasPointerCapture(pointerId)) handle.releasePointerCapture(pointerId);
      for (const pose of poses) {
        pose.restore();
        delete pose.row.dataset.reordering;
      }
      hint.remove();
      container.style.height = height;
      container.style.position = position;
      document.body.style.cursor = oldCursor;
      cleanup.current = null;
    };
    frame = requestAnimationFrame(tick);
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLElement>, id: string) => {
    if (!['ArrowUp', 'ArrowDown'].includes(event.key) || cleanup.current) return;
    event.preventDefault();
    event.stopPropagation();
    const snapshot = current.current;
    const from = snapshot.items.findIndex((item) => item.id === id);
    const to = from + (event.key === 'ArrowUp' ? -1 : 1);
    if (from < 0 || !snapshot.items[to] || snapshot.canCross?.(snapshot.items[from], snapshot.items[to]) === false) return;

    const reduced = motionReduced();
    const before = new Map<HTMLElement, number>();
    if (!reduced) for (const row of rows.current.values()) before.set(row, row.getBoundingClientRect().top);
    for (const animation of keyboardMotion.current.values()) animation.cancel();
    keyboardMotion.current.clear();
    flushSync(() => snapshot.commit(moveItem(snapshot.items, from, to)));
    if (event.currentTarget.isConnected) event.currentTarget.focus({ preventScroll: true });
    const scale = list.current ? list.current.getBoundingClientRect().width / list.current.offsetWidth || 1 : 1;
    for (const [row, top] of before) {
      const delta = (top - row.getBoundingClientRect().top) / scale;
      if (Math.abs(delta) < 0.5 || !row.animate) continue;
      const frames = Array.from({ length: 13 }, (_, index) => ({
        transform: translate(0, index === 12 ? 0 : delta * (1 - rippleProgress(index / 48))),
      }));
      const animation = row.animate(frames, { duration: 250 });
      keyboardMotion.current.set(row, animation);
      animation.onfinish = () => keyboardMotion.current.delete(row);
    }
  };
  return { rows, list, onPointerDown, onKeyDown };
}
