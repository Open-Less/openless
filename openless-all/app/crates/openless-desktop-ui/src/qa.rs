use eframe::icon_data::IconDataExt;
use egui::{Context, Event, LayerId, Modifiers, PointerButton, Pos2, RawInput, Shape};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) fn button(context: &Context, label: &str, response: &egui::Response) {
    if response.enabled() && response.rect.intersects(context.content_rect()) {
        let id = egui::Id::unique(("qa-button", label));
        let frame = context.cumulative_frame_nr();
        context.data_mut(|data| data.insert_temp(id, (frame, response.rect.center())));
    }
}

pub(super) struct Journey {
    root: PathBuf,
    steps: VecDeque<Value>,
    events: VecDeque<Event>,
    started: Instant,
    changed: Instant,
    pending_target: Option<(String, Instant)>,
    pending_image: Option<PathBuf>,
    layout_ready: Option<Instant>,
    startup: Value,
    measured: Vec<Value>,
    completed: Vec<Value>,
    finished: bool,
}

impl Journey {
    pub(super) fn start() -> Option<Self> {
        Self::load("native-qa")
    }

    pub(super) fn start_panel(panel: openless_desktop_bridge::Panel) -> Option<Self> {
        Self::load(&format!("native-qa-{panel:?}"))
    }

    fn load(folder: &str) -> Option<Self> {
        if std::env::var("OPENLESS_QA_HARNESS").as_deref() != Ok("1") {
            return None;
        }
        let root = PathBuf::from(std::env::var_os("OPENLESS_DATA_DIR")?).join(folder);
        let plan = std::fs::read(root.join("steps.json")).ok()?;
        let steps = serde_json::from_slice(&plan).expect("invalid native QA steps");
        let started = Instant::now();
        Some(Self {
            root,
            steps,
            events: VecDeque::new(),
            started,
            changed: started,
            pending_target: None,
            pending_image: None,
            layout_ready: None,
            startup: Value::Null,
            measured: Vec::new(),
            completed: Vec::new(),
            finished: false,
        })
    }

    pub(super) fn input(&mut self, context: &Context, input: &mut RawInput) {
        if let Some(start) = self.layout_ready.take() {
            if let Some(sample) = self.measured.last_mut() {
                sample["releaseToNextFrameMs"] = json!(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        while let Some(event) = self.events.pop_front() {
            self.changed = Instant::now();
            let hold = matches!(event, Event::PointerButton { pressed: true, .. });
            if let Event::Key { modifiers, .. } = &event {
                input.events.push(Event::ModifiersChanged(*modifiers));
            }
            if matches!(event, Event::PointerButton { pressed: false, .. }) {
                if let Some((_, started)) = self.pending_target.as_mut() {
                    *started = self.changed;
                }
            }
            input.events.push(event);
            context.request_repaint();
            if !hold {
                break;
            }
        }
    }

    pub(super) fn observe(
        &mut self,
        context: &Context,
        strings: &Value,
        error: Option<&str>,
        startup: &std::collections::BTreeMap<&'static str, u128>,
    ) {
        if self.finished {
            return;
        }
        if self.startup.is_null() && startup.contains_key("initialDataMs") {
            self.startup = json!(startup);
        }
        if let Some((key, start)) = &self.pending_target {
            if self.events.is_empty() {
                let expected = strings[key.as_str()].as_str().unwrap_or(key);
                if visible_text(context)
                    .iter()
                    .any(|(label, _)| label == expected)
                {
                    self.measured.push(json!({"target":key, "releaseToLayoutMs":start.elapsed().as_secs_f64()*1000.0}));
                    self.layout_ready = Some(*start);
                    self.pending_target = None;
                    context.request_repaint();
                }
            }
        }
        context.request_repaint_after(Duration::from_millis(40));
        if let Some(path) = &self.pending_image {
            if !path.exists() {
                if self.changed.elapsed() >= Duration::from_secs(15) {
                    let failure = json!({"error":"Screenshot was not delivered","step":self.completed.last()});
                    self.finish(Some(failure));
                }
                return;
            }
            self.pending_image = None;
        }
        if !self.events.is_empty() || self.changed.elapsed() < Duration::from_millis(350) {
            return;
        }
        let Some(step) = self.steps.front() else {
            self.finish(None);
            return;
        };
        let labels = visible_text(context);
        let key = step["target"].as_str().unwrap_or_default();
        let label = strings[key].as_str().unwrap_or(key);
        let frame = context.cumulative_frame_nr();
        let point = context
            .data(|data| data.get_temp::<(u64, Pos2)>(egui::Id::unique(("qa-button", label))))
            .filter(|(seen, _)| *seen == frame)
            .map(|(_, point)| point)
            .or_else(|| {
                labels
                    .iter()
                    .find(|(text, _)| text == label)
                    .map(|(_, point)| *point)
            });
        let awaiting_panel = step["waitForVoiceEdit"] == true
            && !self
                .root
                .with_file_name("native-qa-VoiceEdit")
                .join("voice-edit.png")
                .exists();
        let missing = awaiting_panel || (!key.is_empty() && point.is_none());
        let deadline = if key.starts_with("tutorial") { 38 } else { 12 };
        if error.is_some() || self.changed.elapsed() > Duration::from_secs(deadline) {
            capture(context, &self.root, "failure");
            let failure = json!({
                "step":step, "error":error, "visible":labels.iter().map(|(text,_)| text).collect::<Vec<_>>()
            });
            self.finish(Some(failure));
            return;
        }
        if missing && !(step["optional"] == true && self.changed.elapsed() > Duration::from_secs(2))
        {
            return;
        }
        if !missing {
            if let Some(name) = step["capture"].as_str() {
                capture(context, &self.root, name);
                self.pending_image = Some(self.root.join(format!("{name}.png")));
            }
            if step["click"] == true {
                if let Some(target) = step["measure"].as_str() {
                    self.pending_target = Some((target.to_owned(), Instant::now()));
                }
                let position = point.expect("native QA target");
                self.events.push_back(Event::PointerMoved(position));
                for pressed in [true, false] {
                    self.events.push_back(Event::PointerButton {
                        pos: position,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
            if let Some(text) = step["type"].as_str() {
                self.events.push_back(Event::Text(text.into()));
            }
            if let Some(name) = step["key"].as_str() {
                let key = egui::Key::from_name(name).expect("unknown QA key");
                let command = step["command"] == true;
                for pressed in [true, false] {
                    self.events.push_back(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers: Modifiers {
                            command: pressed && command,
                            mac_cmd: pressed && command && cfg!(target_os = "macos"),
                            ctrl: pressed && command && !cfg!(target_os = "macos"),
                            ..Modifiers::NONE
                        },
                    });
                }
            }
            if let Some(width) = step["width"].as_f64() {
                context.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    width as f32,
                    step["height"].as_f64().expect("native QA height") as f32,
                )));
            }
        }
        let mut sample = json!({
            "step":step, "skipped":missing, "elapsedMs":self.started.elapsed().as_millis(),
            "width":context.content_rect().width(), "height":context.content_rect().height()
        });
        // The first render can precede AppKit showing the window. Sample the
        // first visible QA step before dispatching any queued synthetic input.
        if cfg!(target_os = "macos") && self.completed.is_empty() && self.root.ends_with("native-qa") {
            sample["focused"] = json!(context.input(|input| input.viewport().focused));
        }
        self.completed.push(sample);
        let progress = json!({"pid":std::process::id(), "count":self.completed.len(), "step":step});
        std::fs::write(self.root.join("progress.json"), progress.to_string()).expect("QA progress");
        self.steps.pop_front();
        self.changed = Instant::now();
        context.request_repaint();
    }

    fn finish(&mut self, failure: Option<Value>) {
        let result = json!({
            "pid":std::process::id(), "completed":self.completed, "failure":failure, "navigation":self.measured, "startup":self.startup
        });
        let temp = self.root.join("result.tmp");
        std::fs::write(&temp, result.to_string()).expect("write native QA report");
        std::fs::rename(temp, self.root.join("result.json")).expect("finish native QA report");
        self.finished = true;
    }
}

fn visible_text(context: &Context) -> Vec<(String, Pos2)> {
    let mut layers = context.memory(|memory| memory.layer_ids().collect::<Vec<_>>());
    if !layers.contains(&LayerId::background()) {
        layers.insert(0, LayerId::background());
    }
    let bounds = context.content_rect();
    let mut labels = Vec::new();
    for layer in layers.into_iter().rev() {
        let transform = context.layer_transform_to_global(layer).unwrap_or_default();
        context.graphics(|graphics| {
            if let Some(list) = graphics.get(layer) {
                for entry in list.all_entries() {
                    if let Shape::Text(shape) = &entry.shape {
                        let rect = shape.galley.rect.translate(shape.pos.to_vec2());
                        let visible =
                            (transform * rect.intersect(entry.clip_rect)).intersect(bounds);
                        if visible.is_positive() {
                            labels.push((shape.galley.text().to_owned(), visible.center()));
                        }
                    }
                }
            }
        });
    }
    labels
}

fn capture(context: &Context, root: &Path, name: &str) {
    assert!(name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'));
    let destination = root.join(format!("{name}.png"));
    context.request_screenshot(move |image| {
        let icon = egui::IconData {
            width: image.width() as u32,
            height: image.height() as u32,
            rgba: image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect(),
        };
        let bytes = icon.to_png_bytes().expect("encode native QA screenshot");
        let staging = destination.with_extension("png.tmp");
        std::fs::write(&staging, bytes).expect("write native QA screenshot");
        std::fs::rename(staging, destination).expect("finish native QA screenshot");
    });
}
