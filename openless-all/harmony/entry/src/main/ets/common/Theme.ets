/**
 * v2 design tokens for the native HarmonyOS UI.
 *
 * Rules:
 *   - Colors are semantic roles resolved through `app.color.c_*` resources, so
 *     light and dark stay in step and pages never hard-code a hex value.
 *   - Spacing is an 8vp grid with a 4vp step for tight pairs.
 *   - Type is a closed scale: pages may only use these sizes.
 *   - Solid cards use a fine edge and restrained elevation; floating layers
 *     retain their own stronger shadow. Dark cards rely on tonal separation.
 */

/** Semantic color roles. Every getter resolves through the resource manager. */
export class Palette {
  /** Canvas behind the content (system gray). */
  static bgTransparent(): Resource {
    return $r('app.color.c_bg_transparent');
  }

  static bg(): Resource {
    return $r('app.color.c_bg');
  }

  /** Elevated canvas: sheets, dialogs, the window background on wide screens. */
  static bgElevated(): Resource {
    return $r('app.color.c_bg_elev');
  }

  /** Card / list surface. */
  static card(): Resource {
    return $r('app.color.c_card');
  }

  /** Recessed surface inside a card: sub-panels, inputs, chips. */
  static cardAlt(): Resource {
    return $r('app.color.c_card_alt');
  }

  static cardPressed(): Resource {
    return $r('app.color.c_card_pressed');
  }

  /** Hairline border and separators. */
  static line(): Resource {
    return $r('app.color.c_line');
  }

  /** HTML card edge: 8% ink in light, 8% white in dark; not a row divider. */
  static surfaceEdge(): Resource {
    return $r('app.color.c_settings_plain_border');
  }

  /** A border that must stay visible on dark (selected cards, focused inputs). */
  static lineStrong(): Resource {
    return $r('app.color.c_line_strong');
  }

  /** Primary text. */
  static text1(): Resource {
    return $r('app.color.c_text_1');
  }

  /** Secondary text: values, descriptions. */
  static text2(): Resource {
    return $r('app.color.c_text_2');
  }

  /** Tertiary text: captions, hints, placeholders. */
  static text3(): Resource {
    return $r('app.color.c_text_3');
  }

  static onAccent(): Resource {
    return $r('app.color.c_text_on_accent');
  }

  static icon1(): Resource {
    return $r('app.color.c_icon_1');
  }

  static icon2(): Resource {
    return $r('app.color.c_icon_2');
  }

  static accent(): Resource {
    const index = AppStorage.get<number>('accentIndex') ?? 0;
    if (index === 1) return $r('app.color.c_accent_sky');
    if (index === 2) return $r('app.color.c_accent_cyan');
    if (index === 3) return $r('app.color.c_accent_indigo');
    if (index === 4) return $r('app.color.c_accent_emerald');
    return $r('app.color.c_accent');
  }

  static accentSoft(): Resource {
    const index = AppStorage.get<number>('accentIndex') ?? 0;
    if (index === 1) return $r('app.color.c_accent_sky_soft');
    if (index === 2) return $r('app.color.c_accent_cyan_soft');
    if (index === 3) return $r('app.color.c_accent_indigo_soft');
    if (index === 4) return $r('app.color.c_accent_emerald_soft');
    return $r('app.color.c_accent_soft');
  }

  /** Soft opaque sky stops; dark variants deliberately resolve to the flat canvas. */
  static canvasAccent(index: number): Resource {
    if (index === 1) return $r('app.color.c_canvas_accent_sky');
    if (index === 2) return $r('app.color.c_canvas_accent_cyan');
    if (index === 3) return $r('app.color.c_canvas_accent_indigo');
    if (index === 4) return $r('app.color.c_canvas_accent_emerald');
    return $r('app.color.c_canvas_accent_blue');
  }

  static accentPressed(): Resource {
    return Palette.accent();
  }

  static success(): Resource {
    return $r('app.color.c_success');
  }

  static successSoft(): Resource {
    return $r('app.color.c_success_soft');
  }

  static warning(): Resource {
    return $r('app.color.c_warning');
  }

  static warningSoft(): Resource {
    return $r('app.color.c_warning_soft');
  }

  static danger(): Resource {
    return $r('app.color.c_danger');
  }

  static dangerSoft(): Resource {
    return $r('app.color.c_danger_soft');
  }

  /** Segmented-control track and its selected thumb. */
  static control(): Resource {
    return $r('app.color.c_control');
  }

  static controlSelected(): Resource {
    return $r('app.color.c_control_selected');
  }

  static scrim(): Resource {
    return $r('app.color.c_scrim');
  }

  /** Immersive capsule glass: top/bottom gradient stops plus the highlight edge. */
  static glassHi(): Resource {
    return $r('app.color.c_glass_hi');
  }

  static glassLo(): Resource {
    return $r('app.color.c_glass_lo');
  }

  /** Soft tint layered on the dock's system material. */
  static dockTint(): Resource {
    return $r('app.color.c_dock_tint');
  }

  static glassEdge(): Resource {
    return $r('app.color.c_glass_edge');
  }

  static hero(index: number): Resource {
    if (index === 1) return $r('app.color.c_home_hero_1');
    if (index === 2) return $r('app.color.c_home_hero_2');
    return $r('app.color.c_home_hero_0');
  }

  /** Activity heat map ramp, 0 = no dictation that day. */
  static heat(level: number): Resource {
    if (level <= 0) return $r('app.color.c_heat_0');
    if (level === 1) return $r('app.color.c_heat_1');
    if (level === 2) return $r('app.color.c_heat_2');
    if (level === 3) return $r('app.color.c_heat_3');
    return $r('app.color.c_heat_4');
  }
}

/** Spacing scale (vp). */
export class Space {
  static readonly xxs: number = 4;
  static readonly xs: number = 8;
  static readonly sm: number = 12;
  static readonly md: number = 16;
  static readonly lg: number = 24;
  static readonly xl: number = 32;
  static readonly xxl: number = 40;
}

/** Corner radii (vp). */
export class Radius {
  /** Shared controls, cards and modal surfaces. */
  static readonly control: number = 12;
  static readonly icon: number = 10;
  static readonly smallCard: number = 16;
  static readonly card: number = 24;
  static readonly sheet: number = 32;
  /** Mobile settings selectors and account surfaces use the prototype's 28vp tier. */
  static readonly settingsSheet: number = 28;
  static readonly pill: number = 999;
}

/**
 * Type scale copied 1:1 from the iOS AppDesign/SwiftUI text styles so the two
 * apps read the same: body 17, subheadline 15, footnote 13, caption 12,
 * caption2 11, title3 20, title2 22, largeTitle 34.
 */
export class Type {
  /** HTML dev provider picker / confirmation sheet typography. */
  static readonly formValue: number = 16;
  static readonly formHint: number = 13.5;
  static readonly actionMessage: number = 12.5;
  static readonly actionButton: number = 18;
  /** Exact nav2-sheet-tile typography in mobile-ui-wireframe / Android. */
  static readonly languageTile: number = 14.5;
  /** Navigation bar title (iOS inline title, 17 semibold). */
  static readonly navTitle: number = 17;
  static readonly pageTitle: number = 34;
  static readonly section: number = 20;
  static readonly cardTitle: number = 17;
  static readonly body: number = 17;
  /** subheadline: list values, hints, buttons. */
  static readonly label: number = 15;
  /** footnote: captions, section headers, secondary lines. */
  static readonly caption: number = 13;
  /** caption2: tile detail lines. */
  static readonly caption2: number = 11;
  static readonly metric: number = 40;
}

/** Line heights paired with `Type`. */
export class Leading {
  static readonly navTitle: number = 22;
  static readonly pageTitle: number = 41;
  static readonly section: number = 25;
  static readonly cardTitle: number = 22;
  static readonly body: number = 22;
  static readonly label: number = 20;
  static readonly caption: number = 18;
  static readonly caption2: number = 14;
  static readonly metric: number = 46;
}

/** Common control sizes (vp). */
export class Size {
  static readonly touch: number = 44;
  static readonly row: number = 56;
  static readonly rowDouble: number = 72;
  static readonly icon: number = 20;
  static readonly iconSmall: number = 16;
  static readonly toolbarIcon: number = 18;
  static readonly iconLarge: number = 28;
  static readonly tile: number = 40;
}

/** Motion durations (ms). Curves stay on `Curve.EaseOut` / `Curve.Friction`. */
/**
 * Motion tokens copied from iOS `ProductMotion` / `PressFeedbackStyle`:
 * quick 160ms easeOut, standard spring(0.34, 0.88), reduced 120ms.
 * ArkUI has no spring(response:damping:) constructor, so `standard` maps to a
 * friction curve with the same visible settling time; reduce-motion callers use
 * `reduced`.
 * https://developer.huawei.com/consumer/cn/doc/harmonyos-references/ts-animatorproperty
 */
export class Motion {
  /** iOS quick = easeOut 0.16. */
  static readonly quick: number = 160;
  /** Button press feedback (iOS 0.14s, scale 0.98 / opacity 0.8). */
  static readonly press: number = 140;
  /** iOS standard spring settles in roughly 340ms. */
  static readonly base: number = 340;
  static readonly slow: number = 240;
  /** iOS `reduced` = easeOut 0.12. */
  static readonly reduced: number = 120;
  /** iOS Dock expand: UIViewPropertyAnimator(duration: 0.28, dampingRatio: 1). */
  static readonly dock: number = 280;
  /** iOS Dock handoff: 0.12 easeOut. */
  static readonly dockHandoff: number = 120;
  /** HTML --m2-dur-indicator (spring pop) clamped to >=260ms. */
  static readonly indicator: number = 340;
}

/** Breakpoint-dependent layout metrics. */
export class Layout {
  static readonly SM: string = 'sm';
  static readonly MD: string = 'md';
  static readonly LG: string = 'lg';
  static readonly XL: string = 'xl';

  /**
   * Width of the centred column used while a device presents the phone-style UI
   * (portrait tablet / folded phone). A phone keeps the full window; a tablet gets
   * a wider but still bounded column so cards spread out instead of hugging a
   * 393pt phone strip (Huawei Weather uses the same idea).
   */
  static columnMax(bp: string): number {
    if (bp === Layout.XL) return 880;
    if (bp === Layout.LG) return 720;
    if (bp === Layout.MD) return 640;
    return 10000;
  }

  /** Page margins grow with the window. */
  static gutter(bp: string): number {
    if (bp === Layout.XL) return 32;
    if (bp === Layout.LG) return 24;
    if (bp === Layout.SM) return 16;
    return 20;
  }

  /** Max width of a single content column. */
  static contentMax(bp: string): number {
    if (bp === Layout.SM) return 10000;
    if (bp === Layout.MD) return 640;
    if (bp === Layout.LG) return 760;
    return 880;
  }

  static readonly DOCK_FADE_HEIGHT: number = 108;
  static readonly DOCK_MAX: number = 520;
  static readonly DOCK_HEIGHT: number = 62;
  static readonly RAIL_WIDTH: number = 76;

  static dockBarHeight(navBarBottomVp: number = 0): number {
    // Index owns the fullscreen content inset exactly once. The TabBar never
    // adds the measured navBarBottomVp a second time.
    return Layout.DOCK_HEIGHT;
  }

  /** Keep the last item above the floating dock and its fade. */
  static dockClearance(navBarBottomVp: number = 0, bp: string = Layout.SM): number {
    return Layout.isWide(bp) ? Space.lg : Layout.DOCK_FADE_HEIGHT;
  }

  /** Reading columns and multi-pane workspaces have separate width budgets. */
  static wideMax(bp: string): number {
    return bp === Layout.XL ? 1320 : 1120;
  }

  static isWide(bp: string): boolean {
    return bp === Layout.LG || bp === Layout.XL;
  }

  static bodyMax(bp: string, route: string): number {
    // Product destinations fill a tablet's window. Only long-form setup and
    // credential forms keep a reading-width limit, not the page background.
    if (route === 'credentials' || route === 'selection' || route === 'qa') {
      return Layout.contentMax(bp);
    }
    if (route === 'overview') return Layout.contentMax(bp);
    return Layout.isWide(bp) ? Layout.wideMax(bp) : 10000;
  }

  static columnGap(bp: string): number {
    return bp === Layout.SM ? 12 : 16;
  }
}

/** Portrait mobile wireframe geometry and type, in vp/fp. */
export class HomeDesign {
  static readonly heroStage: number = 224;
  static readonly heroHeight: number = 352;
  static readonly heroRadius: number = 26;
  static readonly surfaceRadius: number = Radius.card;
  static readonly heroTitle: number = 18;
  static readonly caption: number = 13;
  static readonly statLabel: number = 12.5;
  static readonly statValue: number = 24;
  static readonly shortcutLabel: number = 16;
  static readonly shortcutHeight: number = 112;
}

/** ArkUI resolves elevation for the current color mode. */
export function cardShadow(): ShadowOptions {
  return { radius: 10, color: $r('app.color.c_card_shadow'), offsetX: 0, offsetY: 2 };
}

/** Prototype blue emphasis: filled actions. */
export function accentShadow(): ShadowOptions {
  return { radius: 16, color: $r('app.color.c_accent_shadow'), offsetX: 0, offsetY: 6 };
}

/** Stable glass elevation, painted from frame one without a material handoff. */
export function dockShadow(): ShadowOptions {
  return { radius: 24, color: $r('app.color.c_dock_shadow'), offsetX: 0, offsetY: 6 };
}

/** Level 2 elevation: floating layers only (sheets, dialogs, floating keys). */
export function floatShadow(): ShadowStyle {
  return ShadowStyle.OUTER_FLOATING_MD;
}
