//! Decisions about the text a polish request may reuse or deliver.

mod edit_distance;
mod history;

pub use edit_distance::bounded_levenshtein;
pub use history::history_echo_detected;
