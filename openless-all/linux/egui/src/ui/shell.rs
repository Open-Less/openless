//! Shell page identity enum.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Overview,
    History,
    QuickNote,
    Vocabulary,
    Styles,
    Marketplace,
    Providers,
    Assistant,
    Translation,
    Corrections,
}
