use std::collections::HashSet;
use std::process::{Command, Stdio};

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};

fn install_fonts(context: &Context) {
    let mut definitions = FontDefinitions::default();
    let mut loaded = HashSet::new();
    for pattern in [
        "sans-serif",
        "sans-serif:lang=zh-cn",
        "sans-serif:lang=ja",
        "sans-serif:lang=ko",
        "sans-serif:lang=ar",
        "sans-serif:lang=hi",
    ] {
        let Ok(output) = Command::new("fc-match")
            .args(["-f", "%{file}", pattern])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let Ok(path) = String::from_utf8(output.stdout) else {
            continue;
        };
        if !loaded.insert(path.clone()) {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > 64 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let name = format!("linux-system-{}", loaded.len());
        definitions
            .font_data
            .insert(name.clone(), FontData::from_owned(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            definitions
                .families
                .entry(family)
                .or_default()
                .push(name.clone());
        }
    }
    let regular = definitions.families[&FontFamily::Proportional].clone();
    for name in ["openless-medium", "openless-semibold"] {
        definitions
            .families
            .insert(FontFamily::Name(name.into()), regular.clone());
    }
    context.set_fonts(definitions);
}

fn main() -> eframe::Result<()> {
    let reduce_motion = std::env::var("OPENLESS_NO_TRANSITION").as_deref() == Ok("1");
    openless_desktop_ui::run(install_fonts, reduce_motion)
}
