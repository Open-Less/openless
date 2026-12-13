use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

use eframe::egui::{Context, FallbackRequest, FontData, FontDefinitions, FontFamily, FontInsert};

#[derive(Default)]
struct FontFiles {
    blobs: HashMap<String, Arc<Vec<u8>>>,
    bytes: u64,
}

impl FontFiles {
    fn load(&mut self, path: &str, index: u32) -> Option<FontInsert> {
        // A TTC can serve several scripts and weights. Count its bytes only once.
        const LIMIT: u64 = 64 * 1024 * 1024;
        let bytes = if let Some(bytes) = self.blobs.get(path) {
            Arc::clone(bytes)
        } else {
            let metadata = std::fs::metadata(path).ok()?;
            if !metadata.is_file() || metadata.len() > LIMIT - self.bytes {
                return None;
            }
            let bytes = Arc::new(std::fs::read(path).ok()?);
            if bytes.len() as u64 > LIMIT - self.bytes {
                return None;
            }
            self.bytes += bytes.len() as u64;
            self.blobs.insert(path.to_owned(), Arc::clone(&bytes));
            bytes
        };
        // Fontconfig stores the variable-font instance in the upper bits.
        let face = index & 0xffff;
        Some(FontInsert {
            name: format!("{path}#{face}"),
            data: FontData::from_blob(bytes, face),
            families: Vec::new(),
        })
    }
}

fn fontconfig(pattern: &str, sorted: bool) -> String {
    let mut command = Command::new("fc-match");
    if sorted {
        command.args(["-s", "-f", "%{file}\t%{index}\t%{charset}\n"]);
    } else {
        command.args(["-f", "%{file}\t%{index}"]);
    }
    command.arg(pattern)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output().ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .unwrap_or_default()
}

fn covers(charset: &str, code: u32) -> bool {
    charset.split_ascii_whitespace().any(|range| {
        let (start, end) = range.split_once('-').unwrap_or((range, range));
        u32::from_str_radix(start, 16).is_ok_and(|first| first <= code)
            && u32::from_str_radix(end, 16).is_ok_and(|last| code <= last)
    })
}

fn install_fonts(context: &Context) {
    let mut definitions = FontDefinitions::default();
    let mut files = FontFiles::default();
    let mut regular = Vec::new();
    let mut bold = Vec::new();
    for (pattern, chain) in [
        ("sans-serif", &mut regular),
        ("sans-serif:weight=demibold", &mut bold),
    ] {
        let location = fontconfig(pattern, false);
        let Some((path, index)) = location.rsplit_once('\t') else {
            continue;
        };
        if let Some(font) = files.load(path, index.parse().unwrap_or_default()) {
            definitions.font_data.entry(font.name.clone()).or_insert_with(|| Arc::new(font.data));
            chain.push(font.name);
        }
    }
    definitions
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .extend(regular.iter().cloned());
    regular.extend(
        definitions.families[&FontFamily::Proportional]
            .iter()
            .cloned(),
    );
    for name in &regular {
        if !bold.contains(name) {
            bold.push(name.clone());
        }
    }
    definitions
        .families
        .insert(FontFamily::Proportional, regular.clone());
    definitions
        .families
        .insert(FontFamily::Name("openless-medium".into()), regular);
    definitions
        .families
        .insert(FontFamily::Name("openless-semibold".into()), bold);
    context.set_fonts(definitions);

    // Query Fontconfig's ordered coverage once per requested weight. Only
    // read files that contain a missing glyph, including on minimal desktops.
    let regular_matches = OnceLock::new();
    let bold_matches = OnceLock::new();
    let files = Mutex::new(files);
    context.add_font_provider(Arc::new(move |request: &FallbackRequest<'_>| {
        let code = request.cluster.chars().next()? as u32;
        let matches = if request.family == &FontFamily::Name("openless-semibold".into()) {
            bold_matches.get_or_init(|| fontconfig("sans-serif:weight=demibold", true))
        } else {
            regular_matches.get_or_init(|| fontconfig("sans-serif", true))
        };
        let mut files = files.lock().ok()?;
        matches.lines().find_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let path = fields.next()?;
            let index = fields.next()?.parse().ok()?;
            if !covers(fields.next()?, code) {
                return None;
            }
            files.load(path, index)
        })
    }));
}

fn main() -> eframe::Result<()> {
    let reduce_motion = std::env::var("OPENLESS_NO_TRANSITION").as_deref() == Ok("1");
    openless_desktop_ui::run(install_fonts, reduce_motion)
}
