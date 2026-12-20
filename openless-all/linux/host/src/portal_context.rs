use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
#[derive(Default)]
struct Context {
    parent: String,
    activation: Option<String>,
    at: Option<Instant>,
    sequence: u64,
}
fn state() -> &'static Mutex<Context> {
    static STATE: OnceLock<Mutex<Context>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}
pub fn valid_parent(parent: &str) -> bool {
    if let Some(id) = parent.strip_prefix("x11:") {
        return !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_hexdigit());
    }
    parent.strip_prefix("wayland:").is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 512
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    })
}
pub fn update(sequence: u64, parent: &str, activation: Option<&str>) -> bool {
    if !parent.is_empty() && !valid_parent(parent) {
        return false;
    }
    if activation.is_some_and(|token| {
        token.is_empty() || token.len() > 4096 || token.chars().any(char::is_control)
    }) {
        return false;
    }
    let mut context = state().lock().unwrap();
    if sequence <= context.sequence {
        return false;
    }
    *context = Context {
        parent: parent.into(),
        activation: activation.map(str::to_owned),
        at: Some(Instant::now()),
        sequence,
    };
    true
}
pub fn parent() -> String {
    let context = state().lock().unwrap();
    if context
        .at
        .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
    {
        context.parent.clone()
    } else {
        String::new()
    }
}
pub fn activation() -> Option<String> {
    let mut context = state().lock().unwrap();
    if context
        .at
        .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
    {
        context.activation.take()
    } else {
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_native_handle_formats_are_accepted() {
        for parent in ["x11:1a2b", "wayland:abc-12_3"] {
            assert!(valid_parent(parent));
        }
        for parent in ["window-title", "x11:1;rm", "wayland:", "wayland:private\n"] {
            assert!(!valid_parent(parent));
        }
    }
}
