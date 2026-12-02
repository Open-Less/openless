import {
  PANEL_DEFAULT_LINEAR,
  sampleCubicBezier,
  sampleSpring,
  sampleSpringByDampingRatio,
  springToFramerTransition,
} from './motionSpring';
import { staggerDelayMs, staggerDelaySec } from './motionStagger';
import {
  DEFAULT_MOTION_TOKENS,
  formatMotionTokensForCopy,
  getMotionTokens,
  isMotionPresetModified,
  resetAllMotionTokens,
  resetMotionPreset,
  scaledDuration,
  setMotionPlaybackRate,
  updateMotionPreset,
} from './motionTokens';
import { resolveExitMountDelayMs } from './useExitMount';

const assert = {
  ok(condition: boolean, message = 'Expected condition to be true') {
    if (!condition) throw new Error(message);
  },
  equal<T>(actual: T, expected: T) {
    if (!Object.is(actual, expected)) {
      throw new Error(`Expected ${expected}, got ${actual}`);
    }
  },
  match(actual: string, expected: RegExp) {
    if (!expected.test(actual)) {
      throw new Error(`Expected ${actual} to match ${expected}`);
    }
  },
};

// 1. Menu bounce curve: cubic-bezier(0.2, 1.45, 0.35, 1) -> ~6.6% overshoot
const menuCurve = sampleCubicBezier([0.2, 1.45, 0.35, 1], 360);
assert.ok(
  menuCurve.overshootPct >= 6.0 && menuCurve.overshootPct <= 7.4,
  `Expected ~6.6% menu overshoot, got ${menuCurve.overshootPct.toFixed(2)}%`,
);
assert.ok(menuCurve.peakTimeMs > 80 && menuCurve.peakTimeMs < 300);

// 2. Centred panel spring (zeta=0.68, 180ms): uses canonical linear() and ~5.4% overshoot
const panelSpring = sampleSpringByDampingRatio(0.68, 180, 20);
assert.equal(panelSpring.linear, PANEL_DEFAULT_LINEAR);
assert.ok(
  panelSpring.overshootPct >= 4.5 && panelSpring.overshootPct <= 6.2,
  `Expected ~5% panel overshoot, got ${panelSpring.overshootPct.toFixed(2)}%`,
);

// Non-default damping ratio still produces valid linear(0, ..., 1)
const customPanel = sampleSpringByDampingRatio(0.5, 180, 20);
assert.match(customPanel.linear, /^linear\(0, .*, 1\)$/);
assert.ok(customPanel.overshootPct > panelSpring.overshootPct);

// 3. Click-on-content preview spring (stiffness 600, damping 26): ~14% travel -> ~3.08% overshoot in size from scale(0.78), ~540ms
const previewSpring = sampleSpring({ stiffness: 600, damping: 26, mass: 1 });
const previewSizeOvershootPct = previewSpring.overshootPct * (1 - 0.78);
assert.ok(
  previewSizeOvershootPct >= 2.7 && previewSizeOvershootPct <= 3.5,
  `Expected ~3% preview size overshoot, got ${previewSizeOvershootPct.toFixed(2)}%`,
);
assert.ok(
  previewSpring.durationMs >= 420 && previewSpring.durationMs <= 650,
  `Expected ~540ms preview settle, got ${previewSpring.durationMs}ms`,
);

// 4. Toast spring (stiffness 600, damping 30) & button follow spring (640 / 38)
const toastSpring = sampleSpring({ stiffness: 600, damping: 30, mass: 1 });
assert.ok(toastSpring.overshootPct >= 7 && toastSpring.overshootPct <= 11);
const buttonSpring = sampleSpring({ stiffness: 640, damping: 38, mass: 1 });
assert.ok(buttonSpring.overshootPct < toastSpring.overshootPct);

// 5. Framer Motion speed scaling keeps damping ratio invariant
const slowFm = springToFramerTransition({ stiffness: 600, damping: 30, mass: 1 }, 0.25);
const baseZeta = 30 / (2 * Math.sqrt(600));
const slowZeta = slowFm.damping / (2 * Math.sqrt(slowFm.stiffness));
assert.ok(Math.abs(baseZeta - slowZeta) < 1e-6);

// 6. Stagger caps after 8 items
assert.equal(staggerDelayMs(0, 30, 8), 0);
assert.equal(staggerDelayMs(3, 30, 8), 90);
assert.equal(staggerDelayMs(8, 30, 8), 240);
assert.equal(staggerDelayMs(15, 30, 8), 240);
assert.equal(staggerDelayMs(5, 30, 8, 1, true), 0);
assert.equal(staggerDelaySec(4, 30, 8), 0.12);

// 7. Live motion token updates, playbackRate, reset, and copy formatting
resetAllMotionTokens();
assert.equal(isMotionPresetModified('menu'), false);
updateMotionPreset('menu', { squash: 0.72, bounceY1: 1.75 });
assert.equal(isMotionPresetModified('menu'), true);
assert.equal(getMotionTokens().menu.squash, 0.72);
setMotionPlaybackRate(0.25);
assert.equal(scaledDuration(180, 'panel'), 720);
assert.equal(resolveExitMountDelayMs(196, false, 0.25), 784);
assert.equal(resolveExitMountDelayMs(196, true, 0.25), 156);
const copied = formatMotionTokensForCopy();
assert.match(copied, /--ol-m-menu-squash: 0\.72;/);
assert.match(copied, /cubic-bezier\(0\.2, 1\.75, 0\.35, 1\)/);
resetMotionPreset('menu');
assert.equal(isMotionPresetModified('menu'), false);
assert.equal(getMotionTokens().menu.squash, DEFAULT_MOTION_TOKENS.menu.squash);
resetAllMotionTokens();

console.log('motionSpring & motionTokens unit tests passed');
