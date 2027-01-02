//! All dimensions are logical design points. Only the OS renderer applies display DPI.

use crate::std::prelude::rust_2024::*;
#[derive(Clone, Copy)]
pub struct Scale(f32);
impl Default for Scale {
    fn default() -> Self {
        Self(1.)
    }
}
impl Scale {
    pub fn new(factor: f32) -> Self {
        if factor.is_finite() && factor > 0. {
            Self(factor)
        } else {
            Self::default()
        }
    }
    pub fn points(self, dp: f32) -> f32 {
        self.0 * dp
    }
}

pub mod tokens {
    pub const SPACE: [f32; 7] = [4., 8., 12., 16., 24., 32., 48.];
    pub const TYPE: [f32; 9] = [11., 12., 13., 14., 15., 18., 21., 26., 28.];
    pub const HEIGHT: [f32; 4] = [28., 34., 40., 44.];
    pub const ICON: [f32; 4] = [12., 14., 16., 20.];
    pub const RADIUS: [f32; 8] = [4., 8., 12., 16., 20., 24., 28., 32.];
    pub const CONTROL_HEIGHT: f32 = HEIGHT[1];
    pub const RADIUS_MD: f32 = RADIUS[2];
    pub const SYSTEM_FONT: &str = ".SystemUIFont";
    pub const HOVER_MS: u64 = 120;
    pub const MENU_MS: u64 = 180;
    pub const PANEL_MS: u64 = 200;
    pub const PAGE_MS: u64 = 220;
    pub const MENU_EXIT_MS: u64 = 120;
    pub const PANEL_EXIT_MS: u64 = 140;
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: u32,
    pub card: u32,
    pub surface: u32,
    pub line: u32,
    pub ink: u32,
    pub text: u32,
    pub secondary: u32,
    pub muted: u32,
    pub sidebar: u32,
    pub idle: u32,
    pub hover: u32,
    pub active: u32,
    pub blue: u32,
    pub subtle: u32,
    pub accent: u32,
    pub green: u32,
    pub red: u32,
    pub popup: u32,
    pub disabled: u32,
    pub disabled_text: u32,
    pub button: u32,
    pub button_border: u32,
    pub warning: u32,
    pub warning_fill: u32,
    pub danger: u32,
}
impl Theme {
    pub fn palette(self) -> Palette {
        let pair = |day, night| if self == Self::Light { day } else { night };
        Palette {
            background: pair(0xffffff, 0x1c1c1f),
            card: pair(0xf8f8f8, 0x242427),
            surface: pair(0xf4f4f5, 0x2a2a2e),
            line: pair(0xe4e4e7, 0x27272a),
            ink: pair(0x09090b, 0xfafafa),
            text: pair(0x3f3f46, 0xd4d4d8),
            secondary: pair(0x52525b, 0xa1a1aa),
            muted: pair(0x676771, 0x9a9aa4),
            sidebar: pair(0xf0f0f1, 0x141417),
            idle: pair(0x676771, 0x93939d),
            hover: pair(0xededef, 0x1c1c1f),
            active: pair(0xdededf, 0x2c2c2e),
            blue: pair(0x2563eb, 0x74b7ff),
            subtle: pair(0xeff4ff, 0x74b7ff),
            accent: pair(0x2563eb, 0x3b82f6),
            green: pair(0x1f6b36, 0x71cd89),
            red: pair(0xdc353e, 0xfd8187),
            popup: pair(0xfcfcfd, 0x252529),
            disabled: pair(0xe4e4e7, 0x2c2c30),
            disabled_text: pair(0x62626b, 0x9a9aa4),
            button: pair(0xffffff, 0x2c2c30),
            button_border: pair(0xe4e4e7, 0x3a3a3f),
            warning: pair(0x9a4d00, 0xfbbf24),
            warning_fill: pair(0xf4e9dc, 0x483e27),
            danger: pair(0xb91c1c, 0xfda4af),
        }
    }
}
