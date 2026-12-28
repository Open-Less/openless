//! The shared recording pipeline, from capture through durable delivery.

mod cancellation;
mod capture;
mod choices;
mod context;
mod delivery;
mod finalization;
mod insertion;
mod persistence;
mod progress;
mod submission;

use super::*;
use insertion::ActiveTextInsertion;
pub(super) use insertion::TextInsertionPreparation;
use persistence::{insertion_failure_code, FailedDictation};
