use crate::{
    Id, Intent, Scene, Theme, renderer,
    std::{prelude::rust_2024::*, vec},
};

/// Native windows retain the system titlebar and safe area. Transparent overlays
/// never take focus. Use a panel for an assistant that accepts keyboard input.
#[derive(Clone)]
pub enum WindowStyle {
    Native { title: String, visible: bool },
    Overlay { input_regions: Vec<[f32; 4]> },
    Panel,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Placement {
    Centered([f32; 2]),
    Bottom {
        size: [f32; 2],
        inset: f32,
    },
    BottomOn {
        size: [f32; 2],
        inset: f32,
        display: u32,
    },
    At([f32; 4]),
}

pub struct WindowScene {
    pub id: Id,
    pub style: WindowStyle,
    pub scene: Scene,
    pub placement: Option<Placement>,
    /// A single explicit activation request. Never applied to a nonactivating overlay.
    pub activate: bool,
}

pub enum WindowEvent {
    Input(Id, Intent),
    Viewport(Id, [f32; 2]),
    Appearance(Id, Theme),
    Active(Id, bool),
    /// A native close gesture. In run_windows the client decides whether to
    /// remove this identity, hide it, or keep its current draft visible.
    CloseRequested(Id),
    /// The application owns the dismissal decision and final shutdown.
    QuitRequested,
    Reopen,
}

/// One main-thread event loop. Each frame replaces the visible set by stable window
/// identity. An empty set keeps the tray running. None shuts the host down.
pub fn run_windows(
    initial: Vec<WindowScene>,
    event: impl FnMut(WindowEvent) + 'static,
    updates: impl AsyncFnMut() -> Option<Vec<WindowScene>> + 'static,
) -> Result<(), String> {
    renderer::run(initial, event, updates, false)
}

/// Single-window clients exit on native close.
pub fn run(
    style: WindowStyle,
    initial: Scene,
    mut intent: impl FnMut(Intent) + 'static,
    mut updates: impl AsyncFnMut() -> Option<Scene> + 'static,
) -> Result<(), String> {
    let frame = move |scene| {
        vec![WindowScene {
            id: 1,
            style: style.clone(),
            scene,
            placement: None,
            activate: false,
        }]
    };
    renderer::run(
        frame(initial),
        move |event| {
            if let WindowEvent::Input(_, input) = event {
                intent(input);
            }
        },
        async move || updates().await.map(&frame),
        true,
    )
}
