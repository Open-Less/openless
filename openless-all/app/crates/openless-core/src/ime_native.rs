//! Local keyboard decoder. Only the opt-in `updates` managers perform I/O;
//! decoding never touches storage or the network.
mod engine;
pub mod hotwords;
pub mod updates;
pub use engine::NativeImeEngine;
mod lattice;
mod lexicon;
pub mod ocr;
mod phonetic;
mod rank;
#[cfg(test)]
mod tests;
mod transaction_adapter;

use crate::{config::ImeModelLayers, ime_pro::Scheme, ime_spatial::Point, ime_transaction::*};
use lexicon::Lexicon;
pub use lexicon::{Kind, Pack};
pub use rank::Models;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Keys(Scheme),
    Nine,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    scope: Scope,
    revision: u64,
    generation: u64,
    mode: Mode,
    policy: PrivacyPolicy,
    layers: ImeModelLayers,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    Stale,
    Privacy,
    Input,
    Resource,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchEvidence {
    pub position: usize,
    pub raw_key: u8,
    pub point: Point,
    pub layout_id: u64,
    pub quality: f32,
    pub timestamp_ms: u64,
}
struct Request<'a> {
    stamp: Stamp,
    raw: &'a str,
    touches: &'a [TouchEvidence],
    /// User-confirmed syllable prefix; unlike fuzzy correction this is hard.
    /// A prefix that no longer matches `raw` is ignored instead of failing.
    locked_prefix: &'a [String],
    previous: &'a str,
    personal: &'a dyn Fn(&str, &str) -> i32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: CandidateId,
    pub text: String,
    pub bytes: Range<usize>,
    pub source: Kind,
    pub score: i64,
    pub completion: bool,
}
pub struct Reply {
    pub(crate) stamp: Stamp,
    pub(crate) raw: String,
    pub(crate) choices: Vec<Choice>,
}

fn decode(
    req: &Request<'_>,
    lex: &impl Lexicon,
    cache: &mut lattice::Cache,
) -> Result<Reply, Reject> {
    decode_inner(req, lex, cache, false)
}

fn decode_inner(
    req: &Request<'_>,
    lex: &impl Lexicon,
    cache: &mut lattice::Cache,
    read_only: bool,
) -> Result<Reply, Reject> {
    let stamp = req.stamp;
    if !stamp.policy.permits(DataUse::LocalCandidates) {
        *cache = Default::default();
        return Err(Reject::Privacy);
    }
    if stamp.generation != lex.generation() {
        return Err(Reject::Stale);
    }
    if req.raw.is_empty()
        || req.raw.len() > 128
        || req.raw.chars().any(char::is_control)
        || req.touches.len() > 128
        || req.touches.iter().any(|sample| {
            !req.raw.is_char_boundary(sample.position)
                || sample.position >= req.raw.len()
                || !sample.quality.is_finite()
                || !(0.0..=1.0).contains(&sample.quality)
        })
    {
        return Err(Reject::Input);
    }
    let choices = lattice::search(req, lex, cache, read_only);
    Ok(Reply {
        stamp,
        raw: req.raw.into(),
        choices,
    })
}

pub mod ffi;
