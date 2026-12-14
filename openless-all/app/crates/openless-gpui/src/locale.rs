use serde_json::Value;

pub const LANGUAGES: [(&str, &str); 8] = [
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
];

pub struct Catalog(Value, String);

impl Catalog {
    pub fn new(preference: &str) -> Self {
        let language = if preference == "system" {
            sys_locale::get_locale().unwrap_or_else(|| "en".into())
        } else {
            preference.to_owned()
        };
        let language = language.to_lowercase().replace('_', "-");
        macro_rules! catalog {
            ($name:literal) => {
                include_str!(concat!("../resources/", $name, ".json"))
            };
        }
        let source = match language.split('-').next().unwrap_or_default() {
            "zh" if ["hant", "tw", "hk", "mo"]
                .iter()
                .any(|s| language.contains(s)) =>
            {
                catalog!("zh-TW")
            }
            "zh" => catalog!("zh-CN"),
            "ja" => catalog!("ja"),
            "ko" => catalog!("ko"),
            "es" => catalog!("es"),
            "fr" => catalog!("fr"),
            "de" => catalog!("de"),
            _ => catalog!("en"),
        };
        Self(
            serde_json::from_str(source).expect("embedded translation catalog"),
            language,
        )
    }

    #[cfg(not(target_os = "linux"))]
    pub fn quit(&self) -> &'static str {
        match self.1.split('-').next().unwrap_or("en") {
            "zh" => "退出 OpenLess",
            "es" => "Salir de OpenLess",
            "fr" => "Quitter OpenLess",
            "de" => "OpenLess beenden",
            "ja" => "OpenLessを終了",
            "ko" => "OpenLess 종료",
            _ => "Quit OpenLess",
        }
    }

    pub fn language(&self) -> &str {
        &self.1
    }

    pub fn text(&self, key: &str) -> String {
        let value = key
            .split('.')
            .try_fold(&self.0, |node, field| node.get(field));
        value.and_then(Value::as_str).unwrap_or(key).to_owned()
    }
}
