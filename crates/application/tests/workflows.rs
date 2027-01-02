//! Exercise the public client contract with isolated in-memory host effects.
mod support;
use Command::*;
use openless_application::facade::{
    assist::*, dictation::*, history::*, knowledge::*, lifecycle::*, marketplace::*, providers::*,
    remote::*, sync::*, *,
};
use openless_dictation_contract::{EditObservation, KeyEvent};
use openless_lifecycle_contract::{Notification, SignedUpdate};
use openless_providers_contract::{ProviderEvent, TextStatus, TextUpdate};
use openless_remote_contract::{PairingAttempt, PairingDecision, RemoteInput, RemoteReply};
use std::{sync::atomic::Ordering::SeqCst, time::Duration};
use support::*;

mod cases;
