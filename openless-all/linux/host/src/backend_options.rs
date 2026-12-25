//! Process-local preferences. Never mutate the environment or the saved settings.
use std::{collections::BTreeMap, sync::OnceLock};

type Options = BTreeMap<String, String>;
static OPTIONS: OnceLock<Options> = OnceLock::new();
const GROUPS: &[(&str, &[&str])] = &[
    (
        "insertion",
        &["fcitx5", "atSpi", "ibus", "remoteDesktop", "syntheticCtrlV"],
    ),
    (
        "active_app",
        &["fcitx5", "atSpi2", "compositor", "foreignToplevel"],
    ),
    ("selection", &["fcitx5", "atSpi2", "primary"]),
    (
        "overlay",
        &["waylandLayerShell", "waylandXdgToplevel", "x11Popup"],
    ),
    (
        "clipboard",
        &["native", "wl-copy", "xclip", "xsel", "fcitx5"],
    ),
    ("device_watch", &["pw-metadata", "pactl"]),
    ("mute", &["wpctl", "pactl"]),
];

fn parse(
    args: Vec<String>,
    env: impl Fn(&str) -> Option<String>,
) -> Result<(Vec<String>, Options), String> {
    let mut args = args.into_iter();
    let mut rest = Vec::new();
    let mut opts = Options::new();
    while let Some(arg) = args.next() {
        if matches!(arg.as_str(), "--" | "ctl" | "--ctl" | "--ask-pdf-worker") {
            rest.push(arg);
            rest.extend(args);
            break;
        }
        let pair = if arg == "--backend" {
            args.next().ok_or("expected --backend group=id[,id]")?
        } else if let Some(pair) = arg.strip_prefix("--backend=") {
            pair.to_owned()
        } else {
            rest.push(arg);
            continue;
        };
        let (group, value) = pair
            .split_once('=')
            .ok_or("expected --backend group=id[,id]")?;
        if !GROUPS.iter().any(|(name, _)| *name == group) {
            return Err("unknown backend group; see --help".into());
        }
        opts.insert(group.into(), value.into());
    }
    for &(group, valid) in GROUPS {
        let key = format!("OPENLESS_LINUX_BACKEND_{}", group.to_ascii_uppercase());
        let Some(value) = opts.remove(group).or_else(|| env(&key)) else {
            continue;
        };
        let mut order = Vec::new();
        for id in value.split(',').map(str::trim) {
            if !valid.contains(&id) {
                return Err(format!(
                    "invalid {group} backend; choose from {}",
                    valid.join(",")
                ));
            }
            if !order.contains(&id) {
                order.push(id);
            }
        }
        opts.insert(group.into(), order.join(","));
    }
    Ok((rest, opts))
}

pub fn initialize(args: Vec<String>) -> Result<Vec<String>, String> {
    let (rest, options) = parse(args, |key| std::env::var(key).ok())?;
    OPTIONS
        .set(options)
        .map_err(|_| "backend options already initialized")?;
    Ok(rest)
}

pub(crate) fn get(group: &str) -> Option<&'static str> {
    OPTIONS.get()?.get(group).map(String::as_str)
}

pub(crate) fn ordered<T>(
    group: &str,
    mut saved: Vec<T>,
    id: impl Fn(&T) -> &'static str,
) -> Vec<T> {
    if let Some(spec) = get(group) {
        saved.sort_by_key(|item| {
            spec.split(',')
                .position(|key| key == id(item))
                .unwrap_or(usize::MAX)
        });
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switches_are_local_and_checked() {
        let (rest, options) = parse(
            [
                "app",
                "--backend",
                "insertion=ibus,ibus,fcitx5",
                "--minimized",
                "--backend=mute=pactl",
            ]
            .map(String::from)
            .to_vec(),
            |key| match key {
                "OPENLESS_LINUX_BACKEND_INSERTION" => Some("atSpi".into()),
                "OPENLESS_LINUX_BACKEND_SELECTION" => Some("primary".into()),
                _ => None,
            },
        )
        .unwrap();
        assert_eq!(rest, ["app", "--minimized"]);
        assert_eq!(options["insertion"], "ibus,fcitx5");
        assert_eq!(options["selection"], "primary");
        assert_eq!(options["mute"], "pactl");
        for invalid in [
            "--backend",
            "--backend=nope=x",
            "--backend=selection=",
            "--backend=mute=wrong",
        ] {
            assert!(parse(vec![invalid.into()], |_| None).is_err());
        }
    }
}
