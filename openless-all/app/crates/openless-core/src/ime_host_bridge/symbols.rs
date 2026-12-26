//! Independent session-only symbol lanes. No counter changes before a verified Applied ack.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Sidebar,
    Page,
}
pub(super) const FIXED: &[&str] = &["，", "。", "？", "！"];
const DYNAMIC: &[&str] = &[
    "、", "；", "：", "…", "—", "（", "）", "@", "#", "%", "+", "-", "/", "=", "&", "*", ",", ".",
    "?", "!", ";", ":", "(", ")", "[", "]", "{", "}", "_", "\\", "|", "~", "<", ">", "€", "£", "¥",
    "•", "^", "\"", "'", "$", "【", "】", "￥", "｛", "｝", "《", "》", "“", "”", "＿", "～", "℃",
    "°", "×", "÷", "√", "π", "·", "……", "——", "...", "--",
];
#[derive(Default)]
pub(super) struct State {
    counts: BTreeMap<(Channel, String), u32>,
    pub intent: Option<(Channel, String)>,
    pub pending: Option<(tx::WriteToken, Channel, String)>,
}
impl State {
    fn rows(&self, channel: Channel, learn: bool) -> Vec<String> {
        let mut dynamic = DYNAMIC.to_vec();
        if learn {
            dynamic.sort_by_key(|s| {
                std::cmp::Reverse(
                    self.counts
                        .get(&(channel, (*s).to_owned()))
                        .copied()
                        .unwrap_or(0),
                )
            });
        }
        FIXED
            .iter()
            .chain(dynamic.iter().take(4))
            .map(|s| (*s).to_owned())
            .collect()
    }
    pub fn ack(&mut self, token: tx::WriteToken, applied: bool, learn: bool) {
        if let Some((expected, channel, symbol)) = self.pending.take() {
            if expected == token && applied && learn {
                let count = self.counts.entry((channel, symbol)).or_default();
                *count = count.saturating_add(1);
            }
        }
    }
}
impl Controller {
    pub(super) fn symbol_layout(
        &mut self,
        channel: Channel,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let policy = self.transaction.policy();
        if !policy.permits(tx::DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        if matches!(
            self.transaction.phase(),
            tx::Phase::PendingCommit
                | tx::Phase::HostWrite
                | tx::Phase::Retryable
                | tx::Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        // Reading a layout does not use document text or authorize a write. An Applied ack
        // may have advanced the native revision before the next composition refresh.
        self.undo_host_state(host.inspect()?)?;
        events.push(Event::SymbolLayout {
            channel,
            symbols: self
                .daily
                .symbols
                .rows(channel, policy.permits(tx::DataUse::Learning)),
        });
        Ok(())
    }
    pub(super) fn symbol_input(
        &mut self,
        channel: Channel,
        symbol: String,
        language: crate::ime_ux::InputLanguage,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        if !FIXED.contains(&symbol.as_str()) && !DYNAMIC.contains(&symbol.as_str()) {
            return self.daily_punctuation(&symbol, language, host, events);
        }
        self.daily.symbols.intent = Some((channel, symbol.clone()));
        let result = if symbol.chars().count() > 1 {
            self.daily_symbol_literal(symbol, host, events)
        } else {
            self.daily_punctuation(&symbol, language, host, events)
        };
        self.daily.symbols.intent = None;
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lanes_fixed_slots_ties_and_privacy() {
        let mut s = State::default();
        s.counts.insert((Channel::Page, "@".into()), 5);
        assert_eq!(&s.rows(Channel::Page, true)[..4], FIXED);
        assert_eq!(s.rows(Channel::Page, true)[4], "@");
        assert_eq!(s.rows(Channel::Sidebar, true)[4], "、");
        assert_eq!(s.rows(Channel::Page, false)[4], "、");
    }
}
