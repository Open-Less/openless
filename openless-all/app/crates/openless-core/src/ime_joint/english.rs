//! Locally authored spelling conventions, not a frequency list. The first two
//! letters alone are weak evidence; only opt in specific productive prefixes.
use std::{collections::BTreeMap, sync::OnceLock};

const FORMS: &[&str] = &[
    "AI",
    "API",
    "App",
    "ASCII",
    "AWS",
    // Broadcast networks and common scientific/technical initialisms. Keep
    // a single conventional display form rather than spending three beam slots.
    "BBC",
    "CBC",
    "CBS",
    "CCTV",
    "CNN",
    "KBS",
    "MBC",
    "NBC",
    "NHK",
    "SBS",
    "TBS",
    "TVB",
    "DNA",
    "RNA",
    "PCR",
    "MRI",
    "GPS",
    "HDMI",
    "NFC",
    "OLED",
    "SSD",
    "WebSocket",
    "PostgreSQL",
    "MySQL",
    "SQLite",
    "Kotlin",
    "NodeJS",
    "Redis",
    "Excel",
    "Outlook",
    "PowerPoint",
    "BIOS",
    "CDN",
    "CLI",
    "CSS",
    "DNS",
    "CPU",
    "Docker",
    "Git",
    "GitHub",
    "GPU",
    "GUI",
    "HTML",
    "HTTP",
    "HTTPS",
    "IEEE",
    "IDE",
    "iOS",
    "IoT",
    "IP",
    "JavaScript",
    "JSON",
    "LLM",
    "macOS",
    "MBA",
    "OCR",
    "ONNX",
    "OpenAI",
    "PDF",
    "Python",
    "RAM",
    "REST",
    "SDK",
    "SSH",
    "SSL",
    "Rust",
    "SQL",
    "TCP",
    "TLS",
    "UDP",
    "UI",
    "URL",
    "USB",
    "UTF",
    "UX",
    "VPN",
    "WiFi",
    "XML",
    "iPhone",
    "iPad",
    "ChatGPT",
    "GPT",
    "OK",
    "Android",
    "Linux",
    "Windows",
    "Chrome",
    "Google",
    "Microsoft",
    "Java",
    "TypeScript",
    "VSCode",
    "WeChat",
    "YouTube",
    "USBTypeC",
    "Bluetooth",
    "MacBook",
    "OpenLess",
    "email",
    "hello",
    "bug",
];

fn forms() -> &'static BTreeMap<String, &'static str> {
    static INDEX: OnceLock<BTreeMap<String, &'static str>> = OnceLock::new();
    INDEX.get_or_init(|| FORMS.iter().map(|&s| (s.to_ascii_lowercase(), s)).collect())
}

pub(crate) fn canonical(key: &str) -> Option<&'static str> {
    const MAX_LEN: usize = {
        let mut n = 0;
        let mut i = 0;
        while i < FORMS.len() {
            if FORMS[i].len() > n {
                n = FORMS[i].len();
            }
            i += 1;
        }
        n
    };
    if key.len() > MAX_LEN {
        return None;
    }
    forms().get(key).copied()
}

pub(crate) fn ambiguous(key: &str) -> bool {
    matches!(
        key,
        "ai" | "he"
            | "can"
            | "an"
            | "you"
            | "me"
            | "in"
            | "is"
            | "do"
            | "go"
            | "hi"
            | "no"
            | "to"
            | "we"
            | "are"
    )
}

/// Sparse, locally authored language-boundary evidence. Look at complete
/// tokens, never an ASCII substring of a longer name. No host text is read.
pub(crate) fn context_gain(surface: &str) -> i64 {
    let Some(start) = surface.find(|c: char| c.is_ascii_alphabetic()) else {
        return 0;
    };
    let (before, tail) = surface.split_at(start);
    let (token, after) = tail.split_at(
        tail.find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(tail.len()),
    );
    let (before, after) = (before.trim_end(), after.trim_start());
    match token {
        "AI" if [
            "助手", "模型", "工具", "应用", "技术", "生成", "绘画", "芯片",
        ]
        .iter()
        .any(|s| after.starts_with(s)) =>
        {
            58
        }
        "email"
            if ["发", "发个", "给我", "收到", "回复", "一封", "发送", "写"]
                .iter()
                .any(|s| before.ends_with(s)) =>
        {
            18
        }
        "API" | "SDK" | "USB" | "HTTP"
            if ["接口", "文档", "协议", "请求", "连接"]
                .iter()
                .any(|s| after.starts_with(s)) =>
        {
            12
        }
        _ => 0,
    }
}

pub(crate) fn predicts_name(prefix: &str) -> bool {
    // No allocation or scan for a fully phonetic suffix.
    forms()
        .range::<str, _>((
            std::ops::Bound::Excluded(prefix),
            std::ops::Bound::Unbounded,
        ))
        .next()
        .is_some_and(|(name, _)| name.starts_with(prefix))
}

/// At most four outgoing edges; inspect a bounded sorted range, not the vocabulary.
pub(crate) fn completions<'a>(prefix: &str, words: &'a BTreeMap<String, u8>) -> Vec<&'a str> {
    if prefix.len() == 2 {
        return match prefix {
            "py" => vec!["Python"],
            "em" => vec!["email"],
            "gi" => vec!["Git", "GitHub"],
            _ => vec![],
        };
    }
    let mut choices: Vec<_> = forms()
        .range(prefix.to_owned()..)
        .take_while(|(k, _)| k.starts_with(prefix))
        .filter(|(k, _)| k.len() > prefix.len())
        .take(4)
        .map(|(_, &v)| v)
        .collect();
    let mut common: Vec<_> = words
        .range(prefix.to_owned()..)
        .take_while(|(k, _)| k.starts_with(prefix))
        .take(24)
        .filter(|(k, _)| k.len() > prefix.len() && canonical(k).is_none())
        .collect();
    common.sort_by_key(|(k, bucket)| (std::cmp::Reverse(**bucket), k.len()));
    choices.extend(
        common
            .into_iter()
            .take(4 - choices.len())
            .map(|(k, _)| k.as_str()),
    );
    choices
}
