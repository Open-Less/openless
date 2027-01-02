//! Match command boundaries without normalizing the retained transcript.
use unicode_normalization::UnicodeNormalization;
fn units(c: char) -> impl Iterator<Item = char> {
    std::iter::once(c)
        .nfkc()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
}

#[derive(Default, Clone)]
pub struct VoiceCommands {
    wake: Vec<char>,
    finish: Vec<char>,
}
impl VoiceCommands {
    pub fn new(wake: Option<&str>, finish: Option<&str>) -> Result<Self, super::Error> {
        let parse = |text: Option<&str>| {
            let Some(value) = text else { return Ok(vec![]) };
            let chars: Vec<_> = value.chars().flat_map(units).collect();
            if chars.is_empty() || chars.len() > 64 || value.chars().any(char::is_control) {
                return Err(super::Error::InvalidSettings);
            }
            Ok(chars)
        };
        Ok(Self {
            wake: parse(wake)?,
            finish: parse(finish)?,
        })
    }
    pub fn matches_wake(phrase: &str, text: &str) -> Result<bool, super::Error> {
        let command = Self::new(Some(phrase), None)?;
        Ok(text.chars().flat_map(units).eq(command.wake))
    }
    pub fn finished(&self, text: &str) -> bool {
        !self.finish.is_empty()
            && text
                .chars()
                .flat_map(units)
                .collect::<Vec<_>>()
                .ends_with(&self.finish)
    }
    pub fn consume(&self, text: &str) -> Option<String> {
        let chars: Vec<_> = text
            .char_indices()
            .flat_map(|(i, c)| units(c).map(move |v| (i, v)))
            .collect();
        let normalized: Vec<_> = chars.iter().map(|(_, v)| *v).collect();
        let end = if !self.finish.is_empty() && normalized.ends_with(&self.finish) {
            chars[normalized.len() - self.finish.len()].0
        } else {
            text.len()
        };
        let body = text
            .get(..end)?
            .trim_end_matches(|c: char| c.is_whitespace() || ",，".contains(c));
        (!body.is_empty()).then(|| body.to_owned())
    }
}
