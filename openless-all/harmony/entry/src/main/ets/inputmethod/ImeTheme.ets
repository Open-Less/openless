// Semantic resources resolve through ArkUI's base/dark qualifiers. Keep Resource
// references (not cached numeric colors) so appearance changes update every panel.
// Resource IDs remain covered by the existing pre-signing verifier.
export class ImeTheme {
  static readonly keyboard: Resource = $r('app.color.ime_panel_background');
  static readonly key: Resource = $r('app.color.ime_key_background');
  static readonly functionKey: Resource = $r('app.color.ime_function_background');
  static readonly label: Resource = $r('app.color.ime_foreground');
  static readonly secondary: Resource = $r('app.color.ime_secondary');
  // HM-Q1: paler than `secondary` -- only for the tiny top-right swipe hints.
  static readonly hintSecondary: Resource = $r('app.color.ime_hint_secondary');
  static readonly accent: Resource = $r('app.color.ime_accent');
  static readonly shadow: Resource = $r('app.color.ime_key_shadow');
  static readonly stroke: Resource = $r('app.color.ime_key_stroke');
  static readonly action: Resource = $r('app.color.ime_key_action');
  static readonly enterPressed: Resource = $r('app.color.ime_enter_pressed');
  static readonly ready: Resource = $r('app.color.ime_status_ready');
  static readonly local: Resource = $r('app.color.ime_status_local');
  static readonly separator: Resource = $r('app.color.ime_separator');
  static readonly voice: Resource = $r('app.color.ime_voice_surface');
  static readonly voicePrimary: Resource = $r('app.color.ime_voice_primary');
  static readonly voiceLabel: Resource = $r('app.color.ime_voice_on_primary');
  static readonly recording: Resource = $r('app.color.ime_voice_recording');
  static readonly wave: Resource = $r('app.color.ime_voice_wave');
  static readonly teal: Resource = $r('app.color.ime_voice_teal');
  static readonly candidatePrimary: Resource = $r('app.color.ime_candidate_primary');
  static readonly blue: Resource = $r('app.color.ime_voice_blue');
  static readonly panel: Resource = $r('app.color.ime_panel_surface');
  static readonly elevated: Resource = $r('app.color.ime_panel_elevated');
  static readonly selected: Resource = $r('app.color.ime_panel_selected');
  static readonly error: Resource = $r('app.color.ime_error');
}
