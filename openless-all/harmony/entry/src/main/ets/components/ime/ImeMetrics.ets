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
  /** Horizontal gutter between two caps of the same row. */
  static readonly GAP: number = 4;
  /** Vertical gutter between two key rows. */
  static readonly ROW_GAP: number = 6;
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
  static readonly TOOLBAR_ICON: number = 21;
  static readonly TILE_ICON: number = 26;
  /** Height of the tool-page indicator row, and top clearance above its dots. */
  static readonly PAGE_DOT_BAR_HEIGHT: number = 24;
  static readonly PAGE_DOT_TOP_CLEARANCE: number = 8;
  /** Primary glyph of a letter cap. */
  static readonly LETTER: number = 20;
  /** Number row above the 26 letters. */
  static readonly DIGIT_ROW: number = 18;
  /** Numeric pad digits. */
  static readonly DIGIT: number = 17;
  /** Numeric pad operators, and compact labels on narrow function caps. */
  static readonly RAIL: number = 13;
  /** Short word labels (空格 / 符号 / 123 / 中英) on a full-width function cap. */
  static readonly FUNCTION: number = 15;
  /** Space bar and other multi-column caps. */
  static readonly SPACE: number = 14;
  /** Enter / return cap. */
  static readonly ENTER: number = 16;
  /** Punctuation caps paint real font ink, so they share the letter size. */
  static readonly PUNCTUATION: number = 20;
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
  /** 中/英 language cap: the target glyph plus its dimmed counterpart. */
  static readonly LANGUAGE: number = 15;
  static readonly LANGUAGE_SMALL: number = 11;
}
