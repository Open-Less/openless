use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::Arc;

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};

fn install_fonts(context: &Context) {
    let mut definitions = FontDefinitions::default();
    let mut files = HashMap::new();
    let mut regular = Vec::new();
    let mut bold = Vec::new();
    for (pattern, heavy) in [
        ("sans-serif", false),
        ("sans-serif:weight=demibold", true),
        ("sans-serif:lang=zh-cn", false),
        ("sans-serif:lang=zh-cn:weight=demibold", true),
        ("sans-serif:lang=ja", false),
        ("sans-serif:lang=ko", false),
        ("sans-serif:lang=ar", false),
        ("sans-serif:lang=hi", false),
    ] {
        let Ok(output) = Command::new("fc-match")
            .args(["-f", "%{file}\n%{index}", pattern])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let Ok(location) = String::from_utf8(output.stdout) else {
            continue;
        };
        let Some((path, index)) = location.rsplit_once('\n') else {
            continue;
        };
        let index = index.parse::<u32>().unwrap_or_default() & 0xffff;
        let Ok(metadata) = std::fs::metadata(path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > 64 * 1024 * 1024 {
            continue;
        }
        let data = files
            .entry(path.to_owned())
            .or_insert_with(|| std::fs::read(path).ok().map(Arc::new));
        let Some(bytes) = data else {
            continue;
        };
        let name = format!("{path}#{index}");
        definitions
            .font_data
            .entry(name.clone())
            .or_insert_with(|| Arc::new(FontData::from_blob(bytes.clone(), index)));
        let chain = if heavy { &mut bold } else { &mut regular };
        if !chain.contains(&name) {
            chain.push(name);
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
}

fn main() -> eframe::Result<()> {
    let reduce_motion = std::env::var("OPENLESS_NO_TRANSITION").as_deref() == Ok("1");
    openless_desktop_ui::run(install_fonts, reduce_motion)
}
