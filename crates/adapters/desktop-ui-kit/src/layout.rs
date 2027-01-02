use crate::std::prelude::rust_2024::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    Row,
    Column,
    Stack,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Align {
    #[default]
    Stretch,
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    Between,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Disclosure {
    pub expanded: bool,
    /// Fully expanded height in logical points, including padding.
    pub extent: f32,
}

/// Logical points throughout. Padding is ordered top, right, bottom, left.
#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    pub width: Option<f32>,
    pub width_fraction: Option<f32>,
    pub height_fraction: Option<f32>,
    /// Absolute insets in top, right, bottom, left order. Omit an edge to leave it free.
    pub position: Option<[Option<f32>; 4]>,
    pub clip: bool,
    pub height: Option<f32>,
    pub min_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
    pub grow: bool,
    pub scroll: bool,
    pub scroll_x: bool,
    pub occlude: bool,
    pub motion: Option<crate::MotionCue>,
    pub slider_default: Option<i32>,
    pub hide_label: bool,
    pub reorder: Option<crate::Id>,
    pub wrap: bool,
    pub padding: [f32; 4],
    pub gap: f32,
    pub radius: f32,
    pub align: Align,
    pub justify: Justify,
    pub background: Option<u32>,
    pub fill_opacity: f32,
    pub tint: Option<u32>,
    pub hover: Option<u32>,
    pub pressed: Option<u32>,
    /// Transparent hit targets over live imagery leave feedback to their child controls.
    pub pointer_fill: bool,
    pub hover_input: bool,
    pub visibility_input: bool,
    /// State announced for a disclosure button.
    pub expanded: Option<bool>,
    /// The matching body remains clipped through its closing transition.
    pub disclosure: Option<Disclosure>,
    pub hover_group: Option<crate::Id>,
    pub show_on_hover: Option<crate::Id>,
    pub border_color: Option<u32>,
    pub opacity: f32,
    pub border: bool,
    pub shadow: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            width: None,
            width_fraction: None,
            height_fraction: None,
            position: None,
            clip: false,
            height: None,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            grow: false,
            scroll: false,
            scroll_x: false,
            occlude: false,
            motion: None,
            slider_default: None,
            hide_label: false,
            reorder: None,
            wrap: false,
            padding: [0.; 4],
            gap: 0.,
            radius: 0.,
            align: Align::Stretch,
            justify: Justify::Start,
            background: None,
            fill_opacity: 1.,
            tint: None,
            hover: None,
            pressed: None,
            pointer_fill: true,
            hover_input: false,
            visibility_input: false,
            expanded: None,
            disclosure: None,
            hover_group: None,
            show_on_hover: None,
            border_color: None,
            opacity: 1.,
            border: false,
            shadow: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub enum Weight {
    #[default]
    Regular,
    Medium,
    Semibold,
    Bold,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct TextStyle {
    pub line_height: Option<f32>,
    pub clamp_lines: Option<usize>,
    pub align: TextAlign,
    pub tabular: bool,
    pub nowrap: bool,
    pub odometer: bool,
    pub mono: bool,
    pub size: f32,
    pub color: Option<u32>,
    pub weight: Weight,
    pub selectable: bool,
    pub truncate: bool,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            size: 14.,
            line_height: None,
            clamp_lines: None,
            align: TextAlign::Left,
            tabular: false,
            nowrap: false,
            odometer: false,
            mono: false,
            color: None,
            weight: Weight::Regular,
            selectable: false,
            truncate: false,
        }
    }
}
