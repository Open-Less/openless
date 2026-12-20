/**
 * One keycap scale for every IME layer.
 *
 * Android keeps a single design geometry per layer (ImeKeyGeometry / ImeKeySpec
 * weights) so a 26-key cap, a T9 cap, a symbol cap and the numeric pad agree on
 * gap, radius, shadow and glyph size. The three Harmony keyboards used to
 * carry their own ad-hoc numbers (14/17/18/19/20 vp glyphs, 3 and 6 vp gaps,
 * radius 5.5 and 9), which made the same class of key look different depending
 * on the layer. They now read this table instead.
 */
export class ImeMetrics {
  /** Horizontal gutter between two caps of the same row (HM-X2: 4 -> 6). */
  static readonly GAP: number = 6;
  /** Vertical gutter between two key rows (HM-X2: 6 -> 8). */
  static readonly ROW_GAP: number = 8;
  /**
   * Baselines the host's keyHeight() formula assumes for the old 6vp row
   * gap; QWERTY compensates its row height against this so the taller
   * gutters never overflow the fixed body box.
   */
  static readonly LEGACY_ROW_GAP: number = 6;
  /** Cap corner radius for letter, function, symbol and numeric caps. */
  static readonly RADIUS: number = 5.5;
  /**
   * Legacy cap-depth values, kept only so existing call sites still compile.
   * ImeKey no longer paints a bottom strip; the cap carries a soft blurred
   * shadow instead (see ImeKey.capShadowOptions).
   */
  static readonly DEPTH: number = 3;
  static readonly NUMERIC_DEPTH: number = 1;
  /**
   * Toolbar / tool-page glyph sizes: one scale for header slots and tiles.
   * 26/28 vp matches Android's pinned-slot glyph ratio (the 30 vp header
   * slot keeps a 4 vp margin around the glyph instead of the old 20 vp,
   * which read as a tiny speck inside the round cap).
   */
  // HM-Q2: header-slot glyph really renders at 25vp inside its 36vp round
  // cap (margin ~5.5vp/side) — was 21vp, a speck. TILE_ICON is the tool-page
  // tile glyph and stays larger than the header slot glyph.
  static readonly TOOLBAR_ICON: number = 28; // jicons: 随槽38->34收至28,防溢槽边
  static readonly TILE_ICON: number = 36;
  /** HM-Q2: actually-rendered enter/backspace Path viewBoxes. Enter is
   *  31x24vp, backspace 31x22vp (longer edge 31vp > the 24-26vp floor the
   *  short edge meets at 24/22vp — see ImeKey.face()). Glyphs scale with
   *  the keyboard height (scaleFor), floored at 0.85x so they never shrink
   *  back to the pre-HM-Q2 size on a short keyboard. */
  // jicons: 回车/删除缩小——原 40x34/40x30 巨框(2.8/2.6vp粗描边)读作黑块,
  // 收至 30x25/30x22 并与工具描边(1.25vp)同族减细后仍清晰;框不溢出窄功能键。
  static readonly ENTER_GLYPH_W: number = 30;
  static readonly ENTER_GLYPH_H: number = 26;
  static readonly DELETE_GLYPH_W: number = 30;
  static readonly DELETE_GLYPH_H: number = 23;
  /** jicons: 键面自绘图标统一描边基准(vp@scale1)。回车/删除/上档/空格槽
   *  共用,消除 2.8/2.6/1.9/1.7 四档粗细;SDK common.d.ts:25294 strokeWidth
   *  默认1vp,Length vp。1.6 在 ~30vp 图标上占比5.3%,比原回车7%细、比
   *  工具1.25略粗(键面需可辨)。*/
  static readonly CAP_GLYPH_STROKE: number = 1.6;
  static readonly GLYPH_MIN_SCALE: number = 0.85;
  /** HM-Q2: symbol-page geometry — 8 columns x 4 rows of compact caps
   *  (not the old 6x5, not a stretched few-column row). Row height tracks
   *  the keyboard height at 0.64x, clamped 28..36vp. */
  static readonly SYMBOL_COLS: number = 8;
  static readonly SYMBOL_ROWS: number = 4;
  static readonly SYMBOL_ROW_H: number = 32;
  /** HM-Q2: height of the symbol page's bottom category/navigation bar
   *  and its glyph size — was full-height (layoutWeight(1) of the rest of
   *  the panel) with 19vp glyphs, reading bloated. */
  static readonly SYMBOL_BAR_HEIGHT: number = 36;
  static readonly SYMBOL_BAR_ICON: number = 15;
  /** HM-Q2: scaled, floored size for a drawn enter/delete glyph. */
  static glyphScaleFor(keyHeight: number): number {
    return Math.max(ImeMetrics.GLYPH_MIN_SCALE, ImeMetrics.scaleFor(keyHeight));
  }
  /** Height of the tool-page indicator row, and top clearance above its dots. */
  static readonly PAGE_DOT_BAR_HEIGHT: number = 24;
  static readonly PAGE_DOT_TOP_CLEARANCE: number = 8;
  /** Primary glyph of a letter cap (HM-X2: 20 -> 18, more breath per cap). */
  static readonly LETTER: number = 18;
  /** Number row above the 26 letters (HM-X2: 18 -> 16). */
  static readonly DIGIT_ROW: number = 16;
  /** Numeric pad digits (HM-X2: 17 -> 16). */
  static readonly DIGIT: number = 16;
  /** Numeric pad operators, and compact labels on narrow function caps.
   *  HM-X2: 13 -> 15; the numeric bottom row's 符号/返回/空格 labels read
   *  as real keys instead of tiny specks. */
  static readonly RAIL: number = 15;
  /** Short word labels (空格 / 符号 / 123 / 中英) on a full-width function cap.
   *  HM-X2: 15 -> 17 so bottom function caps stay legible after the key
   *  height scale is applied. */
  static readonly FUNCTION: number = 17;
  /** Space bar and other multi-column caps. */
  static readonly SPACE: number = 15;
  /** Enter / return cap. */
  static readonly ENTER: number = 17;
  /** Punctuation caps paint real font ink (HM-X2: 20 -> 18). */
  static readonly PUNCTUATION: number = 18;
  /** Secondary hint in the cap's top-right corner. */
  static readonly HINT: number = 10;
  /** Symbol page caps. */
  static readonly SYMBOL: number = 20;
  /** Symbol category glyphs. */
  static readonly CATEGORY: number = 19;
  /** Stroke-panel flat caps (ImeActionButton) corner radius. */
  static readonly FLAT_RADIUS: number = 9;
  /** Stroke glyphs on the stroke grid. */
  static readonly STROKE_GLYPH: number = 26;
  /** Stroke command caps (delete/enter): the wide single glyph of the rail. */
  static readonly STROKE_COMMAND: number = 22;
  /** 中/英 language cap: the target glyph plus its dimmed counterpart.
   *  HM-X2: 15/11 -> 17/12, matching the enlarged FUNCTION scale. */
  static readonly LANGUAGE: number = 17;
  static readonly LANGUAGE_SMALL: number = 12;

  /**
   * HM-Fix-4 dynamic scale: glyph sizes track the keyboard/key height so a
   * resized keyboard never leaves digits, letters and corner hints at
   * mismatched sizes. `keyHeight` is the `h` prop every keyboard already
   * receives (InputMethodPanel derives it from the actual window height),
   * so no new setting is needed. Scale 1.0 at the design height 44 vp,
   * clamped so a tablet or a maximally shrunk keyboard stays legible.
   * Call sites that pass no height keep the legacy static sizes.
   */
  static readonly DESIGN_KEY_HEIGHT: number = 44;
  static readonly MIN_SCALE: number = 0.72;
  static readonly MAX_SCALE: number = 1.3;
  static scaleFor(keyHeight: number): number {
    if (!(keyHeight > 0)) return 1;
    const raw: number = keyHeight / ImeMetrics.DESIGN_KEY_HEIGHT;
    return Math.max(ImeMetrics.MIN_SCALE, Math.min(ImeMetrics.MAX_SCALE, raw));
  }
  static scaled(base: number, keyHeight: number): number {
    return Math.round(base * ImeMetrics.scaleFor(keyHeight) * 10) / 10;
  }
  /**
   * User key-font-size setting -> glyph multiplier. The persisted setting
   * (`key_font_size`, 20/22/24/26, default 22) is the *nominal* letter size;
   * 22 is the design baseline every static size in this table was tuned
   * against, so 22 maps to 1.0 and the other stops scale proportionally
   * (20 -> 0.82, 24 -> 1.09, 26 -> 1.18), clamped to [0.8, 1.2]. An absent
   * or out-of-list value (stale/foreign prefs) falls back to 1.0 so a bad
   * store can never shrink the keyboard to illegibility. Applied only to
   * the primary glyph (ImeKey.glyphSize + the language/mic faces); the
   * corner-hint size/inset are deliberately left on the height scale.
   */
  static keyFontScale(size: number): number {
    const known: number[] = [20, 22, 24, 26];
    const scales: number[] = [0.82, 1.0, 1.09, 1.18];
    const index: number = known.indexOf(size);
    const raw: number = index >= 0 ? scales[index] : 1.0;
    return Math.max(0.8, Math.min(1.2, raw));
  }
  /**
   * Swipe-up corner hint size: derived from its own cap's label size
   * (never a fixed 10 vp), so letters, digits and hints grow together.
   * The floor keeps the hint readable on a maximally shrunk keyboard.
   */
  static hintFor(labelSize: number, keyHeight: number): number {
    // Keys-1 (Android parity): secondary is 28f*designScale vs primary
    // 56f*designScale (ImeTypingPanel.KeyCapView) — pure scaling, NO fixed
    // vp floor. The old fixed 10.5vp floor meant on a shrunk keyboard the
    // badge rivalled the (shrunk) primary glyph and overlapped it.
    // Keep ~0.58x of the *scaled* label size (HM-X2 readability at scale 1
    // is unchanged: 10.4vp) but scale the floor with scaleFor() too.
    const floor: number = Math.round(10.5 * ImeMetrics.scaleFor(keyHeight) * 10) / 10;
    return Math.max(floor, Math.round(ImeMetrics.scaled(labelSize, keyHeight) * 0.58 * 10) / 10);
  }
  /** Corner-hint inset from the cap's top/right edges (vp): clear of the
   *  radius and of the primary glyph, scaled with the keyboard. */
  /**
   * Small-cap guard for the user font-size multiplier: caps the primary
   * glyph so it always fits the measured cap box (width for the label's
   * characters, height for the cap itself), never below a 9vp legibility
   * floor. Only the primary glyph takes this; the corner hint keeps its
   * own height-only scale (keys.progress). Unmeasured caps (0) pass
   * through unchanged.
   */
  static clampGlyphForCap(glyph: number, capWidth: number, capHeight: number, chars: number): number {
    let fit: number = glyph;
    const n: number = Math.max(1, chars);
    if (capWidth > 0) fit = Math.min(fit, (capWidth - 8) / (0.72 * n));
    if (capHeight > 0) fit = Math.min(fit, capHeight * 0.62);
    return Math.max(9, Math.round(fit * 10) / 10);
  }
  static hintInset(keyHeight: number): number {
    // HM-Q1: pulled further in from the right edge (was 6.5) so the hint
    // reads centred in the corner instead of hugging the right border.
    // Keys-1: this stays height-scaled; ImeKey.hintInset() additionally
    // clamps it against the measured cap width so a narrow cap (split
    // thumb halves) never pushes the badge into the primary glyph.
    return Math.round(9 * ImeMetrics.scaleFor(keyHeight) * 10) / 10;
  }
}
