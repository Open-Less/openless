// Pure semantic theme tokens for the HarmonyOS IME presentation layer.
//
// Mirrors the Android reference implementation
// (ImeKeyboardModels.kt: ImePalette, ImeRenderState.kt: ImeSemanticTokens,
// OpenLessImeService.kt: theme_mode three-state resolution). This file is a
// pure model: no ArkUI component, engine or storage imports, so it can be
// unit-tested independently and consumed through @ObservedV2/@Trace or @Prop.
//
// Colours are 0xAARRGGBB numeric values (unsigned doubles, NOT signed Int32 as
// in Kotlin). Never apply bitwise operators to them in ArkTS: bitwise results
// are signed 32-bit integers and would corrupt opaque colours.
//
// Theme switches only replace colour token values; panel roots and editor
// objects are never rebuilt (AC-08). Geometry stays outside the theme except
// for the design-space `imeKeyRadius` helper kept from the Android palette.

/** Persisted `theme_mode` values from the shared `openless_ime_ui` store. */
export enum ImeThemeMode {
  Light = 'light',
  Dark = 'dark',
  System = 'system'
}

/** Preference key kept identical across Android and HarmonyOS. */
export const IME_THEME_MODE_KEY: string = 'theme_mode';

/** Xiaoyi-style light grey base (deliberately not pure white). */
export const IME_PALETTE_LIGHT_SURFACE: number = 0xFFD3D5DA;

/** Dark charcoal surface; its exact value remains the palette dark discriminator. */
export const IME_PALETTE_DARK_SURFACE: number = 0xFF1D1D20;

/**
 * Normalises a stored `theme_mode` value. Absent, empty or unknown values fall
 * back to SYSTEM so the IME follows the OS appearance, matching Android.
 */
export function parseImeThemeMode(raw: string | undefined): ImeThemeMode {
  if (raw === 'light') return ImeThemeMode.Light;
  if (raw === 'dark') return ImeThemeMode.Dark;
  return ImeThemeMode.System;
}

/** Resolves the three-state preference to a concrete dark/light decision. */
export function resolveImeThemeDark(mode: ImeThemeMode, systemDark: boolean): boolean {
  if (mode === ImeThemeMode.Light) return false;
  if (mode === ImeThemeMode.Dark) return true;
  return systemDark;
}

/** Opaque/translucent ARGB semantic palette for the keyboard UI. */
export interface ImePalette {
  /** Panel/keyboard base surface (light grey in light mode, never pure white). */
  readonly surface: number;
  /** Standard key cap fill. */
  readonly key: number;
  /** Auxiliary/function key fill and popup surface. */
  readonly auxiliary: number;
  /** Brand/accent green. */
  readonly accent: number;
  /** Primary label colour (translucent ARGB). */
  readonly text: number;
  /** Secondary label colour (translucent ARGB). */
  readonly secondaryText: number;
  /** Divider lines between rows/keys. */
  readonly separator: number;
  /** Pressed key fill. */
  readonly pressed: number;
  /** Error/destructive indicator colour. */
  readonly error: number;
}

/** True when the palette is the dark one (keeps Android surface compatibility). */
export function imePaletteIsDark(palette: ImePalette): boolean {
  return palette.surface === IME_PALETTE_DARK_SURFACE;
}

/** Bottom stop of the panel background gradient. */
export function imePaletteGradientEnd(palette: ImePalette): number {
  return imePaletteIsDark(palette) ? palette.surface : 0xFFC9CCD1;
}

/** Bottom stop of the candidate strip background. */
export function imePaletteCandidateEnd(palette: ImePalette): number {
  return imePaletteIsDark(palette) ? palette.surface : 0xFFD8DAE0;
}

/** Low-emphasis label colour used for secondary key legends. */
export function imePaletteSecondaryLabel(palette: ImePalette): number {
  return imePaletteIsDark(palette) ? 0x4DFFFFFF : 0x4D000000;
}

/** Key shadow colour; highlighted dark keys use a light halo. */
export function imePaletteShadow(palette: ImePalette, auxiliary: boolean, highlighted: boolean = false): number {
  if (highlighted && imePaletteIsDark(palette)) return 0x4DFFFFFF;
  if (imePaletteIsDark(palette)) return 0xA6000000;
  if (auxiliary || highlighted) return 0x59000000;
  return 0x38000000;
}

/** Key border colour; auxiliary keys use a lighter stroke than letter keys. */
export function imePaletteBorder(palette: ImePalette, auxiliary: boolean): number {
  if (imePaletteIsDark(palette)) {
    return auxiliary ? 0x14FFFFFF : 0x26FFFFFF;
  }
  return auxiliary ? 0x14000000 : 0x26000000;
}

/**
 * Design-space key corner radius (inputs in vp; 1:1 with Android dp).
 * Independent width/height channels, never a fixed dp value.
 */
export function imeKeyRadius(widthVp: number, heightVp: number): number {
  const scale: number = Math.min(widthVp / 1080, heightVp / 628);
  return Math.round(16 * scale);
}

/** Resolves the Android-compatible base palette for light or dark mode. */
export function resolveImePalette(dark: boolean): ImePalette {
  if (dark) {
    const darkPalette: ImePalette = {
      surface: IME_PALETTE_DARK_SURFACE,
      key: 0xFF626268,
      auxiliary: 0xFF3A3A3F,
      accent: 0xFF23C891,
      text: 0xE6FFFFFF,
      secondaryText: 0x73FFFFFF,
      separator: 0x26FFFFFF,
      pressed: 0xFF343438,
      error: 0xFFFF453A
    };
    return darkPalette;
  }
  const lightPalette: ImePalette = {
    surface: IME_PALETTE_LIGHT_SURFACE,
    key: 0xFFFFFFFF,
    auxiliary: 0xFFB2B6BD,
    accent: 0xFF1CC58E,
    text: 0xE6000000,
    secondaryText: 0x73000000,
    separator: 0x26000000,
    pressed: 0xFFA5AAB3,
    error: 0xFFD70015
  };
  return lightPalette;
}

/** Candidate font-size gears (安卓 ImeSemanticTokens.Typography 四档). */
export class ImeTypography {
  readonly candidateSp: number;
  readonly bodySp: number;
  readonly captionSp: number;
  readonly toolSp: number;

  constructor(candidateSp: number = 18.5, bodySp: number = 16, captionSp: number = 13, toolSp: number = 11) {
    this.candidateSp = candidateSp;
    this.bodySp = bodySp;
    this.captionSp = captionSp;
    this.toolSp = toolSp;
  }

  /** Gear 0 → 16sp (small), gear 2 → 22sp (large), otherwise 18.5sp (medium). */
  candidateSpForGear(gear: number): number {
    if (gear === 0) return 16;
    if (gear === 2) return 22;
    return this.candidateSp;
  }
}

/** Focus ring recipe: 2vp stroke in the selected fill colour. */
export class ImeFocus {
  readonly color: number;
  readonly strokeDp: number;

  constructor(color: number, strokeDp: number = 2) {
    this.color = color;
    this.strokeDp = strokeDp;
  }
}

/** Disabled control opacity (α 0.4). */
export class ImeDisabled {
  readonly alpha: number;

  constructor(alpha: number = 0.4) {
    this.alpha = alpha;
  }
}

/** Motion duration recipe; reduced motion collapses to zero duration. */
export class ImeMotion {
  static readonly NORMAL_DURATION_MS: number = 180;

  readonly reduced: boolean;
  readonly durationMs: number;

  constructor(reduced: boolean, durationMs: number) {
    this.reduced = reduced;
    this.durationMs = durationMs;
  }

  static resolve(reduced: boolean): ImeMotion {
    return new ImeMotion(reduced, reduced ? 0 : ImeMotion.NORMAL_DURATION_MS);
  }
}

/**
 * Semantic recipes shared by every IME panel. Pure data: one palette in,
 * every surface/label/focus/typography token out.
 */
export class ImeSemanticTokens {
  readonly palette: ImePalette;
  readonly dark: boolean;
  readonly keyboardSurface: number;
  readonly candidateSurface: number;
  readonly popupSurface: number;
  readonly primaryLabel: number;
  /** Opaque secondary label legible on both key and panel surfaces. */
  readonly secondaryLabel: number;
  /** Selected candidate/mode fill. */
  readonly selectedFill: number;
  /** Label on top of `selectedFill`, always opaque. */
  readonly selectedLabel: number;
  readonly pressedFill: number;
  readonly typography: ImeTypography;
  readonly focus: ImeFocus;
  readonly disabled: ImeDisabled;

  constructor(palette: ImePalette) {
    this.palette = palette;
    this.dark = imePaletteIsDark(palette);
    this.keyboardSurface = palette.surface;
    this.candidateSurface = palette.surface;
    this.popupSurface = palette.auxiliary;
    this.primaryLabel = palette.text;
    this.secondaryLabel = this.dark ? 0xFFE0E0E0 : 0xFF42464D;
    this.selectedFill = this.dark ? 0xFF6CE9BD : 0xFF006B4B;
    this.selectedLabel = this.dark ? 0xFF000000 : 0xFFFFFFFF;
    this.pressedFill = palette.pressed;
    this.typography = new ImeTypography();
    this.focus = new ImeFocus(this.selectedFill, 2);
    this.disabled = new ImeDisabled(0.4);
  }

  /** Motion recipe for the current OS reduced-motion preference. */
  motion(reduced: boolean): ImeMotion {
    return ImeMotion.resolve(reduced);
  }

  /** Resolves semantic tokens from a dark/light decision. */
  static resolve(dark: boolean): ImeSemanticTokens {
    return new ImeSemanticTokens(resolveImePalette(dark));
  }

  /** Resolves semantic tokens from the persisted three-state theme mode. */
  static resolveForMode(mode: ImeThemeMode, systemDark: boolean): ImeSemanticTokens {
    return ImeSemanticTokens.resolve(resolveImeThemeDark(mode, systemDark));
  }
}

/** Convenience resolver mirroring the Android `ImePalette.resolve(dark)` entry. */
export function resolveImeSemanticTokens(dark: boolean): ImeSemanticTokens {
  return ImeSemanticTokens.resolve(dark);
}
