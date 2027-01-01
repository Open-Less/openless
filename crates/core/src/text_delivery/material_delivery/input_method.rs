//! A native input method can commit text directly. Only images need a clipboard offer.
use super::{nonempty, part_text};
use crate::{dictation_references::DeliveryPart, BackendError, BackendErrorCode, InsertOutcome};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receipt {
    Observed,
    /// The shortcut was sent and the same range is still safe for the next part.
    Dispatched,
    /// The target can no longer establish continuity.
    Unconfirmed,
}

pub trait InputMethod {
    fn commit(&mut self, text: &str) -> Result<Receipt, BackendError>;
    /// None is allowed only before an image shortcut could have been dispatched.
    fn paste_image(&mut self, path: &Path) -> Result<Option<Receipt>, BackendError>;
    /// The revision actually borrowed for the first image, before publication.
    fn borrowed_revision(&self) -> Option<u64>;
    fn restore_if_owned(&mut self) -> Result<(), BackendError>;
}

pub fn deliver(
    session: &super::clipboard_delivery::ClipboardSession,
    input: &mut impl InputMethod,
    parts: &[DeliveryPart],
    restore: bool,
    captured: Option<u64>,
) -> Result<InsertOutcome, BackendError> {
    let _delivery = session.settled();
    let result = submit(input, parts);
    let newer = input.borrowed_revision().is_some_and(|revision| {
        !super::clipboard_delivery::revision_matches(captured, Some(revision))
    });
    if restore || newer || result.is_err() {
        if let Err(error) = input.restore_if_owned() {
            log::warn!("[insertion] material restore failed: {:?}", error.code);
        }
    }
    result
}

fn submit(
    input: &mut impl InputMethod,
    parts: &[DeliveryPart],
) -> Result<InsertOutcome, BackendError> {
    let mut outcome = None;
    for part in parts.iter().filter(|part| nonempty(part)) {
        let write = match part {
            DeliveryPart::Text(text) => input.commit(text),
            DeliveryPart::Image { path, .. } => match input.paste_image(path) {
                Ok(None) => input.commit(part_text(part)),
                Ok(Some(receipt)) => Ok(receipt),
                Err(error) => Err(error),
            },
        };
        match write {
            Ok(Receipt::Observed) => {
                outcome.get_or_insert(InsertOutcome::Inserted);
            }
            Ok(Receipt::Dispatched) => outcome = Some(InsertOutcome::PasteSent),
            Ok(Receipt::Unconfirmed) => return Ok(InsertOutcome::PasteSent),
            Err(error) if outcome.is_none() => return Err(error),
            Err(error) => {
                return Err(BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    format!(
                        "Material delivery stopped after a submitted prefix ({:?})",
                        error.code
                    ),
                ));
            }
        }
    }
    outcome.ok_or_else(|| {
        BackendError::new(BackendErrorCode::InvalidArgument, "No material to deliver")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Editor {
        image: Result<Option<Receipt>, BackendError>,
        effects: Vec<String>,
        borrowed: Option<u64>,
    }
    impl InputMethod for Editor {
        fn commit(&mut self, text: &str) -> Result<Receipt, BackendError> {
            self.effects.push(text.to_owned());
            Ok(Receipt::Observed)
        }
        fn paste_image(&mut self, _: &Path) -> Result<Option<Receipt>, BackendError> {
            self.effects.push("offer".into());
            self.image.clone()
        }
        fn borrowed_revision(&self) -> Option<u64> {
            self.borrowed
        }
        fn restore_if_owned(&mut self) -> Result<(), BackendError> {
            self.effects.push("restore".into());
            Ok(())
        }
    }
    fn parts() -> Vec<DeliveryPart> {
        vec![
            DeliveryPart::Text("first".into()),
            DeliveryPart::Image {
                path: "image.png".into(),
                fallback: "path".into(),
            },
            DeliveryPart::Text("last".into()),
        ]
    }
    #[test]
    fn a_path_can_replace_only_an_unsubmitted_image() {
        for (image, result, effects) in [
            (
                None,
                InsertOutcome::Inserted,
                vec!["first", "offer", "path", "last", "restore"],
            ),
            (
                Some(Receipt::Dispatched),
                InsertOutcome::PasteSent,
                vec!["first", "offer", "last", "restore"],
            ),
            (
                Some(Receipt::Unconfirmed),
                InsertOutcome::PasteSent,
                vec!["first", "offer", "restore"],
            ),
        ] {
            let mut editor = Editor {
                image: Ok(image),
                effects: vec![],
                borrowed: None,
            };
            assert_eq!(
                deliver(&Default::default(), &mut editor, &parts(), true, None).unwrap(),
                result
            );
            assert_eq!(editor.effects, effects);
        }
    }
    #[test]
    fn image_loan_protects_the_copy_made_during_recognition_even_when_restore_is_off() {
        for (captured, borrowed, restore) in [
            (Some(5), Some(5), false),
            (Some(5), Some(6), true),
            (None, Some(6), true),
        ] {
            let mut editor = Editor {
                image: Ok(Some(Receipt::Dispatched)),
                effects: vec![],
                borrowed,
            };
            let mut expected = vec!["first", "offer", "last"];
            if restore {
                expected.push("restore");
            }
            assert_eq!(
                deliver(&Default::default(), &mut editor, &parts(), false, captured).unwrap(),
                InsertOutcome::PasteSent
            );
            assert_eq!(editor.effects, expected);
        }
    }

    #[test]
    fn an_interrupted_prefix_is_not_repeated_or_copied_into_a_new_target() {
        for code in [
            BackendErrorCode::Cancelled,
            BackendErrorCode::OutcomeUnknown,
        ] {
            let mut editor = Editor {
                image: Err(BackendError::new(code, "stopped")),
                effects: vec![],
                borrowed: None,
            };
            assert_eq!(
                deliver(&Default::default(), &mut editor, &parts(), false, None)
                    .unwrap_err()
                    .code,
                BackendErrorCode::OutcomeUnknown
            );
            assert_eq!(editor.effects, ["first", "offer", "restore"]);
            editor.effects.clear();
            assert_eq!(
                deliver(&Default::default(), &mut editor, &parts()[1..], false, None)
                    .unwrap_err()
                    .code,
                code
            );
            assert_eq!(editor.effects, ["offer", "restore"]);
        }
    }
}
