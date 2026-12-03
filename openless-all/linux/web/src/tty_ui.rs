//! Small, input-driven terminal dashboard. No renderer, worker pool, model, or polling.
use serde_json::{json, Value};
use std::io::{self, BufRead, IsTerminal, Read, Write};

const DISPLAY_CHARS: usize = 4096;
const LIST_ITEMS: usize = 32;

/// Never interpret model text, device names, or history as terminal escapes.
fn safe_text(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect()
}
fn choice() -> Result<Option<String>, String> {
    print!("> ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    let size = io::stdin()
        .lock()
        .take(128)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    if size == 0 {
        return Ok(None);
    }
    if !line.ends_with('\n') {
        return Err("Terminal command exceeds 127 bytes or input was interrupted".into());
    }
    Ok(Some(line.trim().to_owned()))
}
fn request(value: Value) -> Result<Value, String> {
    let reply = super::send_ctl(value)?;
    if reply["ok"] != true {
        return Err(safe_text(
            reply["error"].as_str().unwrap_or("Backend command failed"),
            512,
        ));
    }
    Ok(reply)
}
fn status() -> Result<(), String> {
    let value = request(json!({"cmd":"status"}))?;
    for (label, key) in [
        ("Version", "version"),
        ("Session", "session"),
        ("Recording", "dictationPhase"),
        ("Style", "activeStylePackId"),
        ("Microphone", "microphoneDevice"),
        ("Keyring", "keyring"),
    ] {
        println!(
            "{label:12} {}",
            safe_text(value[key].as_str().unwrap_or("default / unavailable"), 160)
        );
    }
    Ok(())
}
struct OwnedRecording {
    id: Option<String>,
}
impl Drop for OwnedRecording {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let _ = super::send_ctl(json!({"cmd":"cancel","sessionId":id}));
        }
    }
}
fn record() -> Result<(), String> {
    // No direct insertion: the TTY owns only the session it started, not the
    // desktop's ongoing recording or a changing focus target.
    let started = request(json!({"cmd":"dictate_start","translate":false,"note":false}))?;
    let id = started["sessionId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Backend did not return a session ID")?
        .to_owned();
    let mut owned = OwnedRecording {
        id: Some(id.clone()),
    };
    println!("Recording: Enter/Space to finish; Esc/Ctrl+C/q to cancel.");
    if !super::wait_for_terminal_finish() {
        request(json!({"cmd":"cancel","sessionId":id}))?;
        owned.id = None;
        println!("Recording cancelled.");
        return Ok(());
    }
    println!("Transcribing...");
    let result = request(json!({"cmd":"dictate_finish","sessionId":id,"copy":false}))?;
    owned.id = None;
    println!("Result (preview up to {DISPLAY_CHARS} characters; full text remains in history):");
    println!(
        "{}",
        safe_text(result["text"].as_str().unwrap_or(""), DISPLAY_CHARS)
    );
    Ok(())
}
fn history() -> Result<(), String> {
    let response = request(json!({"cmd":"history","limit":10}))?;
    let items = response["entries"]
        .as_array()
        .ok_or("Backend returned invalid history")?;
    if items.is_empty() {
        println!("History is empty.");
    }
    for (index, item) in items.iter().take(10).enumerate() {
        println!(
            "{}. {}",
            index + 1,
            safe_text(super::history_entry_text(item), 320)
        );
    }
    Ok(())
}
fn select_device_or_style(microphone: bool) -> Result<(), String> {
    let response = request(json!({"cmd":if microphone{"mics"}else{"styles"}}))?;
    let key = if microphone { "microphones" } else { "styles" };
    let items = response[key]
        .as_array()
        .ok_or("Backend returned an invalid list")?;
    if microphone {
        println!("0. System default microphone");
    }
    for (index, item) in items.iter().take(LIST_ITEMS).enumerate() {
        let active = item[if microphone { "selected" } else { "active" }] == true;
        println!(
            "{}{}. {}",
            if active { "*" } else { " " },
            index + 1,
            safe_text(item["name"].as_str().unwrap_or("Unnamed"), 120)
        );
    }
    if items.len() > LIST_ITEMS {
        println!("Showing the first {LIST_ITEMS} entries; use the CLI for other entries.");
    }
    println!("Enter a number to select, or press Enter to return.");
    let Some(input) = choice()? else {
        return Ok(());
    };
    if input.is_empty() {
        return Ok(());
    }
    let number = input
        .parse::<usize>()
        .map_err(|_| "Enter a listed number")?;
    if microphone && number == 0 {
        request(json!({"cmd":"set_mic","name":"default"}))?;
        println!("Selection updated.");
        return Ok(());
    }
    let item = number
        .checked_sub(1)
        .filter(|n| *n < LIST_ITEMS)
        .and_then(|n| items.get(n))
        .ok_or("Selection is outside the displayed list")?;
    let value = item[if microphone { "name" } else { "id" }]
        .as_str()
        .ok_or("Selected entry has no identifier")?;
    request(if microphone {
        json!({"cmd":"set_mic","name":value})
    } else {
        json!({"cmd":"set_style","id":value})
    })?;
    println!("Selection updated.");
    Ok(())
}

pub fn run(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("Usage: openless ctl tui (connects to an existing backend)");
        return 2;
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("TTY dashboard requires terminal stdin and stdout; use openless ctl status --json for scripts.");
        return 2;
    }
    println!(
        "OpenLess terminal dashboard — no GUI, no automatic recording, no background polling."
    );
    if let Err(error) = status() {
        eprintln!("{}", safe_text(&error, 512));
        return 1;
    }
    loop {
        println!(
            "\n[r] Record  [h] History  [s] Status  [p] Style  [m] Microphone  [q] Exit client"
        );
        println!("Type a letter and press Enter. Exiting leaves the backend running.");
        let command = match choice() {
            Ok(Some(command)) => command,
            Ok(None) => return 0,
            Err(error) => {
                eprintln!("{error}");
                return 1;
            }
        };
        let result = match command.as_str() {
            "q" | "quit" => return 0,
            "r" => record(),
            "h" => history(),
            "s" | "" => status(),
            "p" => select_device_or_style(false),
            "m" => select_device_or_style(true),
            _ => {
                println!("Unknown command; use r/h/s/p/m/q.");
                continue;
            }
        };
        if let Err(error) = result {
            eprintln!("Operation failed: {}", safe_text(&error, 512));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_content_is_bounded_and_cannot_emit_controls() {
        let value = safe_text("\u{1b}]52;c;secret\u{7}\ntext\u{202e}", 100);
        assert!(!value.chars().any(char::is_control));
        assert!(!value.contains('\u{202e}'));
        assert_eq!(safe_text("中文test", 2), "中文");
        assert_eq!(
            safe_text(&"x".repeat(100_000), DISPLAY_CHARS).len(),
            DISPLAY_CHARS
        );
    }
}
