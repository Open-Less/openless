//! Disposable rendering process. It has no credentials, microphone, models,
//! hotkey listener, or business state. Closing the parent pipe closes this UI.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use eframe::egui;
use openless_capsule::pill::{self, DefaultCapsule};
use openless_capsule::renderer::CapsuleAction;
use openless_capsule::{
    read_message, write_message, Action, Frame, HostMessage, Picker, ThemeMode, UiMessage, PROTOCOL_VERSION,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod frost;
mod platform;

#[derive(Default)]
struct IncomingSlot {
    latest_frame: Option<(Box<Frame>, Option<Picker>)>,
    closed: bool,
}

struct CapsuleApp {
    incoming: Arc<Mutex<IncomingSlot>>,
    outgoing: std::io::Stdout,
    frame: Option<Frame>,
    picker: Option<Picker>,
    last_highlight: Option<(u64, usize)>,
    shown: bool,
    window: Arc<winit::window::Window>,
    capsule: DefaultCapsule,
    reduce_motion: bool,
    frost: frost::Backdrop,
}

impl eframe::App for CapsuleApp {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let (closed, latest_frame) = {
            let mut slot = self.incoming.lock().unwrap_or_else(|e| e.into_inner());
            (slot.closed, slot.latest_frame.take())
        };
        if closed {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let Some((frame, picker)) = latest_frame {
            if !frame.visible() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if self
                .frame
                .as_ref()
                .is_none_or(|current| frame.sequence >= current.sequence)
            {
                // Do not show an empty renderer during font/window initialization.
                if let Some(bounds) = frame.bounds.filter(|bounds| {
                    self.frame.as_ref().and_then(|previous| previous.bounds) != Some(*bounds)
                }) {
                    platform::place(&self.window, bounds);
                }
                self.picker = picker;
                self.frame = Some(*frame);
                if !self.shown {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    self.shown = true;
                }
            }
        }
        let Some(frame) = &self.frame else {
            return;
        };
        let dark = match frame.theme {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => ui.ctx().system_theme() == Some(egui::Theme::Dark),
        };
        let scale = ui.ctx().pixels_per_point();
        let mut surfaces = Vec::new();
        let mut regions = Vec::new();
        let mut choice = None;
        let action = if frame.state.style == "siri" && !frame.state.selection_polish {
            #[cfg(target_os = "macos")]
            self.frost.update(&self.window, None, false, scale);
            if let Some(rect) = siri_transcript(ui, frame) {
                surfaces.push((rect, 12.0));
            }
            openless_capsule::renderer::paint_siri(
                ui, &frame.state, &frame.labels, self.reduce_motion, &mut surfaces,
            )
        } else {
            let action = self.capsule.show(ui, frame, dark, self.reduce_motion);
            #[cfg(target_os = "macos")]
            self.frost.update(&self.window, self.capsule.glass_surface(), dark, scale);
            surfaces.extend_from_slice(self.capsule.surfaces());
            regions = self.capsule.input_regions(frame);
            if let Some(chip) = self.capsule.language_button() {
                let id = ui.scope_id().with(("language", &frame.session_id));
                if ui.interact(chip, id, egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                {
                    choice = Some(match &self.picker {
                        Some(menu) => Action::Dismiss { token: menu.token },
                        None => Action::OpenLanguage,
                    });
                }
            }
            action
        };
        if let Some(menu) = &self.picker {
            let highlight = (menu.token, menu.highlighted);
            let reveal = self.last_highlight != Some(highlight);
            let (bounds, picked) = picker_list(ui, menu, dark, reveal, self.reduce_motion);
            self.last_highlight = Some(highlight);
            regions.push(bounds);
            surfaces.push((bounds, 12.0));
            choice = picked.or(choice);
        } else {
            self.last_highlight = None;
        }
        #[cfg(target_os = "windows")]
        self.frost.clip(&self.window, &surfaces, scale);
        platform::update_input_regions(&self.window, &regions, scale);
        if !regions.is_empty() {
            // Detect entry from a click-through part of this non-activating window.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
        let (action_session, action) = match action {
            CapsuleAction::None => {
                let Some(choice) = choice else { return };
                (frame.session_id.as_str(), choice)
            }
            CapsuleAction::Cancel => (frame.session_id.as_str(), Action::Cancel),
            CapsuleAction::CancelProcessing => {
                let Some(job) = frame.processing_session_id.as_deref() else { return };
                (job, Action::Cancel)
            }
            CapsuleAction::Confirm => (frame.session_id.as_str(), Action::Confirm),
        };
        if frame.accepts(action_session, frame.sequence, action) {
            let message = UiMessage::Action {
                version: PROTOCOL_VERSION,
                session_id: action_session.to_owned(),
                sequence: frame.sequence,
                action,
            };
            if write_message(&mut self.outgoing, &message).is_err() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

fn picker_list(
    ui: &mut egui::Ui,
    menu: &Picker,
    dark: bool,
    reveal: bool,
    reduced: bool,
) -> (egui::Rect, Option<Action>) {
    use egui::{pos2, vec2, Align, Button, Layout, Rect, ScrollArea, UiBuilder};
    let stage = ui.max_rect();
    let bottom = stage.bottom() - 164.0;
    let height = (menu.labels.len() as f32 * 30.0 + 38.0).min(206.0);
    let rect = Rect::from_min_size(pos2(stage.center().x - 120.0, bottom - height), vec2(240.0, height));
    let mut child = ui.new_child(UiBuilder::new()
        .id_salt(("capsule-picker", menu.token))
        .max_rect(rect.shrink(6.0))
        .layout(Layout::top_down(Align::Min)));
    let visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    child.painter().rect_filled(rect, 12, visuals.window_fill);
    child.painter().rect_stroke(rect, 12, visuals.window_stroke, egui::StrokeKind::Inside);
    child.style_mut().visuals = visuals;
    if reduced {
        child.style_mut().animation_time = 0.0;
    }
    let token = menu.token;
    let mut action = None;
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.set_height(22.0);
        if ui.small_button("×").clicked() {
            action = Some(Action::Dismiss { token });
        }
    });
    ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
        for (index, label) in menu.labels.iter().enumerate() {
            let label = if menu.selected == Some(index) { format!("✓  {label}") } else { label.clone() };
            let button = Button::selectable(menu.highlighted == index, label).truncate();
            let response = ui.add_sized([ui.available_width(), 26.0], button);
            if reveal && index == menu.highlighted {
                response.scroll_to_me(Some(Align::Center));
            }
            if response.clicked() {
                action = Some(Action::Pick { token, index });
            }
        }
    });
    (rect, action)
}

/// Keep the latest words in view even when the transcript exceeds the strip.
fn siri_transcript(ui: &egui::Ui, frame: &Frame) -> Option<egui::Rect> {
    let transcript = frame.transcript.trim();
    if !frame.show_transcript || transcript.is_empty() || frame.leaving {
        return None;
    }
    let stage = ui.max_rect();
    let area = egui::Rect::from_center_size(
        egui::pos2(stage.center().x, stage.bottom() - 134.0), egui::vec2(436.0, 40.0),
    );
    let start = transcript.char_indices().rev().nth(159).map_or(0, |(index, _)| index);
    let tail = transcript[start..].replace(['\r', '\n'], " ");
    let painter = ui.painter().with_clip_rect(area.shrink(6.0));
    ui.painter().rect_filled(area, 12, egui::Color32::from_black_alpha(205));
    let galley = painter.layout_no_wrap(tail,
        egui::FontId::proportional(frame.transcript_font_size.clamp(12.0, 20.0)),
        egui::Color32::WHITE,
    );
    let mut position = area.center() - galley.size() * 0.5;
    position.x = position.x.min(area.right() - 8.0 - galley.size().x);
    painter.galley(position, galley, egui::Color32::WHITE);
    Some(area)
}

/// Installs the regular family plus the medium and semibold families the
/// pill asks for. Files are memory-mapped, so only pages holding drawn glyphs
/// become resident instead of reading ~60 MB of collections per helper.
fn install_fonts(ctx: &egui::Context) {
    configure_fonts(ctx, false);
}

fn install_desktop_fonts(ctx: &egui::Context) {
    configure_fonts(ctx, true);
}

#[derive(Default)]
struct FontFiles(HashMap<PathBuf, Option<Arc<memmap2::Mmap>>>);

impl FontFiles {
    fn open(&mut self, path: &std::path::Path) -> Option<Arc<memmap2::Mmap>> {
        self.0.entry(path.to_owned()).or_insert_with(|| {
            let file = std::fs::File::open(path).ok()?;
            // SAFETY: system font files are not truncated while the helper runs.
            unsafe { memmap2::Mmap::map(&file) }.ok().map(Arc::new)
        }).clone()
    }
}

fn configure_fonts(ctx: &egui::Context, desktop: bool) {
    let mut fonts = egui::FontDefinitions::default();
    let bundled = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut files = FontFiles::default();
    let mut primary_baseline = None;
    let mut chains: [Vec<String>; 3] = Default::default();
    for slot in platform::font_slots() {
        for ((chain, candidates), weight) in chains.iter_mut().zip(slot).zip([400.0, 500.0, 600.0]) {
            let found = candidates.into_iter().find_map(|(path, face)| {
                let map = files.open(&path)?;
                let baseline = baseline(&map, face)?;
                Some((format!("{}#{face}", path.display()), map, face, baseline))
            });
            let Some((mut name, map, face, baseline)) = found else {
                continue;
            };
            let weighted = desktop && (name.contains("SFNS.ttf") || name.contains("SegUIVar.ttf"));
            if weighted {
                name.push_str(&format!("-{weight}"));
            }
            if !fonts.font_data.contains_key(&name) {
                // egui centres a fallback face's own line box in the row;
                // CSS keeps every glyph on the primary face's baseline.
                let primary = *primary_baseline.get_or_insert(baseline);
                let tweak = egui::FontTweak {
                    y_offset_factor: primary - baseline,
                    coords: if weighted {
                        egui::epaint::text::VariationCoords::new([("wght", weight)])
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                };
                let data = egui::FontData::from_blob(map, face).tweak(tweak);
                fonts.font_data.insert(name.clone(), Arc::new(data));
            }
            chain.push(name);
        }
    }
    let [regular, medium, semibold] = chains;
    if desktop {
        fonts.families.entry(egui::FontFamily::Monospace).or_default().extend(regular.iter().cloned());
    }
    for (family, chain) in [
        (egui::FontFamily::Proportional, regular),
        (egui::FontFamily::Name(pill::MEDIUM_FAMILY.into()), medium),
        (egui::FontFamily::Name(pill::SEMIBOLD_FAMILY.into()), semibold),
    ] {
        // egui's bundled faces stay behind the system ones as a last resort.
        let names = chain.into_iter().chain(bundled.iter().cloned()).collect();
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);

    // egui requests a face only after the configured chain misses a cluster.
    // Reuse the same mapping for all families and for scripts sharing a file.
    let files = Mutex::new(files);
    ctx.add_font_provider(Arc::new(move |request: &egui::FallbackRequest<'_>| {
        use skrifa::MetadataProvider;
        let character = request.cluster.chars().next()?;
        let mut files = files.lock().ok()?;
        platform::fallback_fonts(character).into_iter().find_map(|path| {
            let map = files.open(&path)?;
            let font = skrifa::FontRef::from_index(&map, 0).ok()?;
            font.charmap().map(character)?;
            let offset = baseline(&map, 0)?;
            let tweak = egui::FontTweak {
                y_offset_factor: primary_baseline.unwrap_or(offset) - offset,
                ..Default::default()
            };
            Some(egui::FontInsert {
                name: format!("{}#0", path.display()),
                data: egui::FontData::from_blob(map, 0).tweak(tweak),
                families: Vec::new(),
            })
        })
    }));
}

/// Baseline below the centre of egui's line box for this face, in em: half
/// of ascent + descent − line gap (descent is negative). Faces without
/// supported outlines are rejected before entering the fallback chain.
fn baseline(bytes: &[u8], face: u32) -> Option<f32> {
    use skrifa::{instance::LocationRef, instance::Size, raw::TableProvider, MetadataProvider, Tag};
    let font = skrifa::FontRef::from_index(bytes, face).ok()?;
    [*b"glyf", *b"CFF ", *b"CFF2"]
        .into_iter()
        .any(|tag| font.table_data(Tag::new(&tag)).is_some())
        .then_some(())?;
    let _ = font.head().ok()?;
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    let em = f32::from(metrics.units_per_em.max(1));
    Some(0.5 * (metrics.ascent + metrics.descent - metrics.leading) / em)
}

fn main() -> eframe::Result<()> {
    let mode = std::env::args_os().nth(1);
    if mode.as_deref() == Some(std::ffi::OsStr::new("--desktop")) {
        #[cfg(windows)]
        return openless_desktop_ui::run_window(
            install_desktop_fonts,
            platform::reduce_motion(),
            eframe::NativeOptions {
                viewport: platform::desktop_viewport(),
                ..Default::default()
            },
            |_| Ok(()),
        );
        #[cfg(not(windows))]
        return openless_desktop_ui::run(install_desktop_fonts, platform::reduce_motion());
    }
    platform::configure_early().map_err(eframe::Error::AppCreation)?;
    if mode.as_deref() == Some(std::ffi::OsStr::new("--overlay")) {
        return openless_desktop_ui::run_window(
            install_desktop_fonts,
            platform::reduce_motion(),
            eframe::NativeOptions {
                event_loop_builder: Some(Box::new(platform::configure_event_loop)),
                ..Default::default()
            },
            platform::configure_native,
        );
    }
    let incoming = Arc::new(Mutex::new(IncomingSlot::default()));
    let incoming_for_reader = Arc::clone(&incoming);
    let context = Arc::new(Mutex::new(None::<egui::Context>));
    let context_for_reader = Arc::clone(&context);
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        loop {
            let message = read_message::<HostMessage>(&mut input).ok().flatten();
            let done = {
                let mut slot = incoming_for_reader
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                match message {
                    Some(HostMessage::Frame { version, frame, picker }) if version == PROTOCOL_VERSION => {
                        if !frame.visible() {
                            slot.closed = true;
                            true
                        } else {
                            if slot
                                .latest_frame
                                .as_ref()
                                .is_none_or(|(current, _)| frame.sequence >= current.sequence)
                            {
                                slot.latest_frame = Some((frame, picker));
                            }
                            false
                        }
                    }
                    _ => {
                        slot.closed = true;
                        true
                    }
                }
            };
            if let Some(ctx) = context_for_reader
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
                ctx.request_repaint();
            }
            if done {
                return;
            }
        }
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OpenLess Capsule")
            .with_inner_size([460.0, 158.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_visible(false)
            .with_resizable(false),
        window_builder: Some(Box::new(platform::configure_window)),
        event_loop_builder: Some(Box::new(platform::configure_event_loop)),
        ..Default::default()
    };
    eframe::run_native(
        "OpenLess Capsule",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            platform::configure_native(cc)?;
            *context.lock().unwrap() = Some(cc.egui_ctx.clone());
            write_message(
                &mut std::io::stdout(),
                &UiMessage::Ready {
                    version: PROTOCOL_VERSION,
                },
            )?;
            cc.egui_ctx.request_repaint();
            let window = cc
                .winit_window()
                .cloned()
                .ok_or("native capsule has no window")?;
            Ok(Box::new(CapsuleApp {
                incoming,
                outgoing: std::io::stdout(),
                frame: None,
                picker: None,
                last_highlight: None,
                shown: false,
                frost: frost::Backdrop::new(&window),
                window,
                capsule: DefaultCapsule::default(),
                reduce_motion: platform::reduce_motion()
                    || std::env::var("OPENLESS_NO_TRANSITION").as_deref() == Ok("1"),
            }))
        }),
    )
}
