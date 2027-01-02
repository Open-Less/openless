use futures::{executor::block_on, future::poll_fn};
use openless_assist_contract::{AssistError, AttachmentSource};
use openless_lifecycle_contract::*;
use openless_os_common::{Attachments, Instance, Shell};
use openless_values::LocationId;
use std::fs;

#[test]
fn forwarding_stops_with_the_owner_and_stale_actions_never_replay() {
    let base = tempfile::tempdir().unwrap();
    let client = Instance::under(base.path());
    block_on(async {
        {
            let primary = Instance::under(base.path());
            assert_eq!(
                primary.claim_or_forward(CliIntent::ShowMain).await,
                Ok(InstanceRole::Primary)
            );
            let mut stream = primary.forwarded();
            for intent in [
                CliIntent::OpenSettings,
                CliIntent::StartDictation,
                CliIntent::ToggleQa,
                CliIntent::ToggleDictation,
                CliIntent::Quit,
            ] {
                assert_eq!(
                    client.claim_or_forward(intent).await,
                    Ok(InstanceRole::Forwarded)
                );
                if intent != CliIntent::Quit {
                    assert_eq!(
                        poll_fn(|cx| stream.as_mut().poll_next(cx)).await,
                        Some(Ok(intent))
                    );
                }
            }
        }
        assert_eq!(
            client.claim_or_forward(CliIntent::ShowMain).await,
            Ok(InstanceRole::Primary)
        );
        let mut stream = client.forwarded();
        let other = Instance::under(base.path());
        assert_eq!(
            other.claim_or_forward(CliIntent::CancelDictation).await,
            Ok(InstanceRole::Forwarded)
        );
        assert_eq!(
            poll_fn(|cx| stream.as_mut().poll_next(cx)).await,
            Some(Ok(CliIntent::CancelDictation))
        );
    });
}
#[test]
fn attachment_grants_have_explicit_limits_and_revocation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.TXT");
    fs::write(&path, "text").unwrap();
    let catalog = Attachments::default();
    let id = catalog.grant(&path).unwrap();
    block_on(async {
        assert!(matches!(
            catalog.read(id, 3).await,
            Err(AssistError::AttachmentTooLarge)
        ));
        let attachment = catalog.read(id, 4).await.unwrap();
        assert_eq!(attachment.contents, b"text");
        assert_eq!(attachment.media_type, "text/plain");
        let image = root.path().join("sniffed.txt");
        fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();
        let png = catalog.grant(&image).unwrap();
        assert_eq!(catalog.read(png, 8).await.unwrap().media_type, "image/png");
        catalog.revoke(id);
        for key in [id, LocationId(1)] {
            assert!(matches!(
                catalog.read(key, 4).await,
                Err(AssistError::AttachmentUnavailable)
            ));
        }
    });
}
#[test]
fn shell_drives_main_loop_and_receives_real_action_order() {
    let shell = Shell::new();
    let mut ui = shell.events().unwrap();
    let mut actions = shell.actions();
    let dispatch = async {
        shell
            .perform(Window::Capsule, WindowAction::Show)
            .await
            .unwrap();
        shell.set_state(TrayState::Recording).await.unwrap();
        shell.notify(Notification::CopiedToClipboard).await.unwrap();
        assert_eq!(
            poll_fn(|cx| actions.as_mut().poll_next(cx)).await,
            Some(Ok(CliIntent::StopDictation))
        );
    };
    let handle = async {
        use futures::StreamExt;
        use openless_os_common::UiEffect;
        for expected in [
            UiEffect::Window(Window::Capsule, WindowAction::Show),
            UiEffect::Tray(TrayState::Recording),
            UiEffect::Notify(Notification::CopiedToClipboard),
        ] {
            let event = ui.next().await.unwrap();
            assert_eq!(event.effect, expected);
            event.finish(Ok(()));
        }
        shell.trigger(CliIntent::StopDictation).unwrap();
    };
    block_on(async {
        futures::join!(dispatch, handle);
    });
}
