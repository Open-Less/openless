use gpui::{App, BoxShadow, Hsla, Window, point, px, rgb, rgba};
use gpui_component::Theme;

/// OpenLess corner radii tokens (1:1 with `openless-all/app/src/styles/tokens.css` & `continuous-corners.css`).
pub(super) const RADIUS_CARD: f32 = 28.0;
pub(super) const RADIUS_DIALOG: f32 = 32.0;
pub(super) const RADIUS_PANEL: f32 = 16.0;
pub(super) const RADIUS_CONTROL: f32 = 12.0;
pub(super) const RADIUS_BUTTON: f32 = 20.0;
pub(super) const RADIUS_SEGMENTED: f32 = 24.0;
pub(super) const RADIUS_SEGMENTED_INNER: f32 = 20.0;
pub(super) const RADIUS_SIDEBAR_ITEM: f32 = 8.0;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub is_dark: bool,
    // Surfaces
    pub canvas: Hsla,
    pub surface: Hsla,
    pub surface_raised: Hsla,
    pub surface_2: Hsla,
    /// Legacy alias for `surface_raised`.
    pub card: Hsla,
    /// Legacy alias for `surface_2`.
    pub muted: Hsla,
    pub sidebar: Hsla,
    pub sidebar_hover: Hsla,
    pub sidebar_active: Hsla,
    /// Legacy alias for `sidebar_active`.
    pub active: Hsla,
    // Hairlines & borders
    pub line: Hsla,
    pub line_strong: Hsla,
    pub line_soft: Hsla,
    // Typography inks
    pub ink: Hsla,
    pub ink_2: Hsla,
    pub ink_3: Hsla,
    pub ink_4: Hsla,
    pub ink_5: Hsla,
    /// Legacy alias for `ink_2`.
    pub secondary: Hsla,
    /// Legacy alias for `ink_3`.
    pub subtle: Hsla,
    /// Legacy alias for `ink_4`.
    pub faint: Hsla,
    /// `--ol-choice-idle-ink`
    pub inactive: Hsla,
    pub choice_hover_ink: Hsla,
    pub choice_active_ink: Hsla,
    pub choice_hover_bg: Hsla,
    pub choice_active_bg: Hsla,
    // Accent & semantics
    pub blue: Hsla,
    /// Legacy alias for `blue`.
    pub accent: Hsla,
    pub blue_hover: Hsla,
    pub blue_soft: Hsla,
    pub blue_ring: Hsla,
    pub primary_solid_bg: Hsla,
    pub primary_solid_ink: Hsla,
    pub primary_solid_hover: Hsla,
    pub primary_solid_press: Hsla,
    pub accent_solid_bg: Hsla,
    pub accent_solid_hover: Hsla,
    pub accent_solid_press: Hsla,
    pub accent_solid_ink: Hsla,
    pub danger_solid_bg: Hsla,
    pub danger_solid_hover: Hsla,
    pub danger_solid_press: Hsla,
    pub danger_solid_ink: Hsla,
    pub ok: Hsla,
    pub ok_soft: Hsla,
    pub warn: Hsla,
    pub warn_soft: Hsla,
    pub err: Hsla,
    // Controls & overlays
    pub field_bg: Hsla,
    pub select_popover_bg: Hsla,
    pub select_popover_border: Hsla,
    pub toggle_off_bg: Hsla,
    pub toggle_knob: Hsla,
    pub overlay_bg: Hsla,
    pub pill_bg: Hsla,
    pub pill_blue_bg: Hsla,
    pub pill_blue_border: Hsla,
    pub pill_ok_bg: Hsla,
    pub pill_selected_bg: Hsla,
    pub pill_selected_ink: Hsla,
    pub toast_bg: Hsla,
    pub toast_line: Hsla,
    pub toast_muted: Hsla,
    pub control_muted: Hsla,
    pub control_muted_strong: Hsla,
    pub control_border: Hsla,
    // Charts & heatmap
    pub bar: Hsla,
    pub heat: [u32; 5],
}

impl Palette {
    pub fn light() -> Self {
        let surface: Hsla = rgb(0xffffff).into();
        let surface_raised: Hsla = rgb(0xf8f8f8).into();
        let surface_2: Hsla = rgb(0xf4f4f5).into();
        let sidebar_active: Hsla = rgb(0xdededf).into();
        let ink_2: Hsla = rgb(0x3f3f46).into();
        let ink_3: Hsla = rgb(0x52525b).into();
        let ink_4: Hsla = rgb(0x71717a).into();
        let blue: Hsla = rgb(0x2563eb).into();
        Self {
            is_dark: false,
            canvas: surface,
            surface,
            surface_raised,
            surface_2,
            card: surface_raised,
            muted: surface_2,
            sidebar: rgb(0xf0f0f1).into(),
            sidebar_hover: rgb(0xe6e6e7).into(),
            sidebar_active,
            active: sidebar_active,
            line: rgb(0xe4e4e7).into(),
            line_strong: rgb(0xd4d4d8).into(),
            line_soft: rgb(0xf4f4f5).into(),
            ink: rgb(0x09090b).into(),
            ink_2,
            ink_3,
            ink_4,
            ink_5: rgb(0xd4d4d8).into(),
            secondary: ink_2,
            subtle: ink_3,
            faint: ink_4,
            inactive: rgb(0x85858e).into(),
            choice_hover_ink: rgb(0x18181b).into(),
            choice_active_ink: rgb(0x000000).into(),
            choice_hover_bg: rgba(0x0000000a).into(),
            choice_active_bg: rgba(0x00000013).into(),
            blue,
            accent: blue,
            blue_hover: rgb(0x1d4ed8).into(),
            blue_soft: rgb(0xeff4ff).into(),
            blue_ring: rgba(0x2563eb38).into(),
            primary_solid_bg: rgb(0x09090b).into(),
            primary_solid_ink: rgb(0xffffff).into(),
            primary_solid_hover: rgb(0x272729).into(),
            primary_solid_press: rgb(0x070709).into(),
            accent_solid_bg: blue,
            accent_solid_hover: rgb(0x1d4ed8).into(),
            accent_solid_press: rgb(0x1e51c1).into(),
            accent_solid_ink: rgb(0xffffff).into(),
            danger_solid_bg: rgb(0xdc2626).into(),
            danger_solid_hover: rgb(0xc62222).into(),
            danger_solid_press: rgb(0xb01e1e).into(),
            danger_solid_ink: rgb(0xffffff).into(),
            ok: rgb(0x16a34a).into(),
            ok_soft: rgb(0xecfdf5).into(),
            warn: rgb(0xd97706).into(),
            warn_soft: rgb(0xfff7ed).into(),
            err: rgb(0xdc2626).into(),
            field_bg: rgba(0x09090b0f).into(),
            select_popover_bg: rgb(0xfcfcfd).into(),
            select_popover_border: rgba(0x0000001a).into(),
            toggle_off_bg: rgba(0x00000026).into(),
            toggle_knob: rgb(0xffffff).into(),
            overlay_bg: rgba(0x0f11164d).into(),
            pill_bg: rgba(0xeff1f5cc).into(),
            pill_blue_bg: rgba(0x60a5fa24).into(),
            pill_blue_border: rgba(0x60a5fa3d).into(),
            pill_ok_bg: rgba(0x4ade8024).into(),
            pill_selected_bg: rgb(0x18181b).into(),
            pill_selected_ink: rgb(0xffffff).into(),
            toast_bg: rgb(0xffffff).into(),
            toast_line: rgba(0x00000012).into(),
            toast_muted: rgb(0x6e6d7b).into(),
            control_muted: rgba(0x09090b0d).into(),
            control_muted_strong: rgba(0x09090b17).into(),
            control_border: rgb(0xe4e4e7).into(),
            bar: rgb(0xa1a1aa).into(),
            heat: [0xe5e5e5, 0xc5dafa, 0x91baff, 0x5995ef, 0x2563eb],
        }
    }

    pub fn dark() -> Self {
        let surface: Hsla = rgb(0x1c1c1f).into();
        let surface_raised: Hsla = rgb(0x232325).into();
        let surface_2: Hsla = rgb(0x2a2a2e).into();
        let sidebar_active: Hsla = rgb(0x2c2c2e).into();
        let ink_2: Hsla = rgb(0xd4d4d8).into();
        let ink_3: Hsla = rgb(0xa1a1aa).into();
        let ink_4: Hsla = rgb(0x71717a).into();
        let blue: Hsla = rgb(0x74b7ff).into();
        Self {
            is_dark: true,
            canvas: rgb(0x0c0c0e).into(),
            surface,
            surface_raised,
            surface_2,
            card: surface_raised,
            muted: surface_2,
            sidebar: rgb(0x141417).into(),
            sidebar_hover: rgb(0x1c1c1f).into(),
            sidebar_active,
            active: sidebar_active,
            line: rgb(0x27272a).into(),
            line_strong: rgb(0x3f3f46).into(),
            line_soft: rgb(0x1f1f23).into(),
            ink: rgb(0xfafafa).into(),
            ink_2,
            ink_3,
            ink_4,
            ink_5: rgb(0x3f3f46).into(),
            secondary: ink_2,
            subtle: ink_3,
            faint: ink_4,
            inactive: rgb(0x7d7d86).into(),
            choice_hover_ink: rgb(0xe4e4e7).into(),
            choice_active_ink: rgb(0xffffff).into(),
            choice_hover_bg: rgba(0xffffff09).into(),
            choice_active_bg: rgba(0xffffff1a).into(),
            blue,
            accent: blue,
            blue_hover: rgb(0x93c5fd).into(),
            blue_soft: rgba(0x74b7ff29).into(),
            blue_ring: rgba(0x74b7ff57).into(),
            primary_solid_bg: rgb(0x3b82f6).into(),
            primary_solid_ink: rgb(0xf8fbff).into(),
            primary_solid_hover: rgb(0x3678e2).into(),
            primary_solid_press: rgb(0x2f68c5).into(),
            accent_solid_bg: rgb(0x3b82f6).into(),
            accent_solid_hover: rgb(0x60a5fa).into(),
            accent_solid_press: rgb(0x2f68c5).into(),
            accent_solid_ink: rgb(0xf8fbff).into(),
            danger_solid_bg: rgb(0xef4444).into(),
            danger_solid_hover: rgb(0xd73d3d).into(),
            danger_solid_press: rgb(0xbf3636).into(),
            danger_solid_ink: rgb(0xffffff).into(),
            ok: rgb(0x4ade80).into(),
            ok_soft: rgba(0x4ade8024).into(),
            warn: rgb(0xf59e0b).into(),
            warn_soft: rgba(0xf59e0b24).into(),
            err: rgb(0xf87171).into(),
            field_bg: rgb(0x26262a).into(),
            select_popover_bg: rgb(0x26262a).into(),
            select_popover_border: rgba(0xe2e8f01f).into(),
            toggle_off_bg: rgba(0xe2e8f02e).into(),
            toggle_knob: rgb(0xfafafa).into(),
            overlay_bg: rgba(0x05080da3).into(),
            pill_bg: rgba(0xe2e8f012).into(),
            pill_blue_bg: rgba(0x74b7ff29).into(),
            pill_blue_border: rgba(0x74b7ff4d).into(),
            pill_ok_bg: rgba(0x4ade8029).into(),
            pill_selected_bg: rgb(0x3b82f6).into(),
            pill_selected_ink: rgb(0xf4f7fb).into(),
            toast_bg: rgb(0x1c1c1e).into(),
            toast_line: rgba(0xffffff1a).into(),
            toast_muted: rgb(0x9b9aa7).into(),
            control_muted: rgba(0xe2e8f00f).into(),
            control_muted_strong: rgba(0xe2e8f01a).into(),
            control_border: rgba(0xe2e8f01c).into(),
            bar: rgb(0x65656c).into(),
            heat: [0x343436, 0x384a6b, 0x395d99, 0x396fc7, 0x3b82f6],
        }
    }

    pub fn shadow_sm(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![BoxShadow {
                color: rgba(0x0000002b).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
            }]
        } else {
            vec![BoxShadow {
                color: rgba(0x0f11160a).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
            }]
        }
    }

    pub fn shadow_popover(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![BoxShadow {
                color: rgba(0x0000009e).into(),
                offset: point(px(0.), px(14.)),
                blur_radius: px(36.),
                spread_radius: px(-8.),
            }]
        } else {
            vec![BoxShadow {
                color: rgba(0x0f111638).into(),
                offset: point(px(0.), px(12.)),
                blur_radius: px(28.),
                spread_radius: px(-8.),
            }]
        }
    }

    pub fn shadow_dialog(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![
                BoxShadow {
                    color: rgba(0x00000080).into(),
                    offset: point(px(0.), px(28.)),
                    blur_radius: px(64.),
                    spread_radius: px(-16.),
                },
                BoxShadow {
                    color: rgba(0x0000004d).into(),
                    offset: point(px(0.), px(8.)),
                    blur_radius: px(24.),
                    spread_radius: px(-8.),
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: rgba(0x121c3038).into(),
                    offset: point(px(0.), px(28.)),
                    blur_radius: px(72.),
                    spread_radius: px(-18.),
                },
                BoxShadow {
                    color: rgba(0x121c3024).into(),
                    offset: point(px(0.), px(8.)),
                    blur_radius: px(24.),
                    spread_radius: px(-10.),
                },
            ]
        }
    }

    pub fn shadow_toast(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![BoxShadow {
                color: rgba(0x00000059).into(),
                offset: point(px(0.), px(4.)),
                blur_radius: px(16.),
                spread_radius: px(-2.),
            }]
        } else {
            vec![BoxShadow {
                color: rgba(0x0f11161f).into(),
                offset: point(px(0.), px(4.)),
                blur_radius: px(14.),
                spread_radius: px(-2.),
            }]
        }
    }

    pub fn shadow_knob(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: rgba(0x00000040).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
        }]
    }
}

/// Synchronize `gpui_component`'s global Theme with OpenLess's exact design tokens so
/// `Input`, `PopupMenu`, `Tooltip`, and scrollbars blend seamlessly with custom controls.
pub(super) fn sync_gpui_theme(palette: Palette, window: &mut Window, cx: &mut App) {
    let theme = Theme::global_mut(cx);
    theme.radius = px(RADIUS_CONTROL);
    theme.radius_lg = px(RADIUS_PANEL);
    theme.shadow = false;
    theme.colors.background = palette.surface;
    theme.colors.foreground = palette.ink;
    theme.colors.border = palette.line;
    theme.colors.input = palette.line_strong;
    theme.colors.ring = palette.blue;
    theme.colors.caret = palette.blue;
    theme.colors.selection = palette.blue_ring;
    theme.colors.muted = palette.surface_2;
    theme.colors.muted_foreground = palette.ink_3;
    theme.colors.accent = palette.choice_hover_bg;
    theme.colors.accent_foreground = palette.ink;
    theme.colors.popover = palette.select_popover_bg;
    theme.colors.popover_foreground = palette.ink;
    theme.colors.primary = palette.primary_solid_bg;
    theme.colors.primary_foreground = palette.primary_solid_ink;
    theme.colors.primary_hover = palette.primary_solid_hover;
    theme.colors.primary_active = palette.primary_solid_press;
    theme.colors.secondary = palette.surface;
    theme.colors.secondary_foreground = palette.ink;
    theme.colors.secondary_hover = palette.surface_2;
    theme.colors.secondary_active = palette.sidebar_active;
    theme.colors.danger = palette.danger_solid_bg;
    theme.colors.danger_foreground = palette.danger_solid_ink;
    theme.colors.danger_hover = palette.danger_solid_hover;
    theme.colors.danger_active = palette.danger_solid_press;
    theme.colors.list = palette.select_popover_bg;
    theme.colors.list_hover = palette.choice_hover_bg;
    theme.colors.list_active = palette.choice_active_bg;
    theme.colors.list_active_border = palette.blue;
    theme.colors.sidebar = palette.sidebar;
    theme.colors.sidebar_foreground = palette.ink;
    theme.colors.sidebar_border = palette.line;
    theme.colors.sidebar_accent = palette.sidebar_active;
    theme.colors.sidebar_accent_foreground = palette.ink;
    theme.colors.overlay = palette.overlay_bg;
    theme.scrollbar_show = gpui_component::scroll::ScrollbarShow::Hover;
    theme.colors.scrollbar = gpui::transparent_black();
    theme.colors.scrollbar_thumb = if palette.is_dark {
        rgba(0xffffff2e).into()
    } else {
        rgba(0x0000002e).into()
    };
    theme.colors.scrollbar_thumb_hover = if palette.is_dark {
        rgba(0xffffff47).into()
    } else {
        rgba(0x00000047).into()
    };
    window.refresh();
}
