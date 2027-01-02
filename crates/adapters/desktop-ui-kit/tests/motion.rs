use openless_desktop_ui_kit::*;

#[test]
fn tuning_can_be_replayed_and_reset_without_mutating_another_window() {
    let mut profile = MotionProfile::default();
    let original = profile.clone();
    assert_eq!(profile.caption(MotionKind::Menu), "0% · 180 ms");
    profile.slow = true;
    assert_eq!(profile.caption(MotionKind::Panel), "0% · 800 ms");
    let page = profile.rows(MotionKind::Page);
    let speed = page.iter().find(|row| row.key == "speed").unwrap();
    profile.adjust(MotionKind::Page, "speed", speed.max);
    assert_eq!(profile.caption(MotionKind::Page), "0% · 440 ms");
    profile.adjust(MotionKind::Menu, "squash", -100);
    profile.adjust(MotionKind::List, "stagger", i32::MAX);
    let export = profile.tokens();
    assert!(export.contains("MENU_SQUASH: f32 = 0.50;"));
    assert!(export.contains("LIST_STAGGER_MS: f32 = 80.0;"));
    assert!(original.tokens().contains("MENU_SQUASH: f32 = 0.92;"));
    profile.reset(MotionKind::Menu);
    assert!(!profile.changed(MotionKind::Menu));
    assert!(profile.changed(MotionKind::List));
    assert!(profile.slow);
    profile.reset(MotionKind::List);
    assert_eq!(profile.tokens(), original.tokens());
    for kind in MotionKind::ALL {
        let mut changed = original.clone();
        for row in original.rows(kind) {
            assert_eq!(row.value, row.default);
            let outer = if row.value == row.max {
                row.min
            } else {
                row.max
            };
            changed.adjust(kind, row.key, outer);
            assert!(changed.changed(kind));
            assert_ne!(
                changed
                    .rows(kind)
                    .iter()
                    .find(|r| r.key == row.key)
                    .unwrap()
                    .formatted,
                row.formatted
            );
            changed.reset(kind);
            assert_eq!(changed, original);
        }
    }
}

#[test]
fn keyboard_modal_scope_prevents_background_actions_and_the_chart_is_passive() {
    let mut scene = Scene::new(vec![Control::new(
        3,
        "Timing",
        Kind::MotionCurve(MotionKind::Panel),
    )]);
    scene.shortcuts = vec![Shortcut::Gallery, Shortcut::MotionTuning];
    let mut ui = Interface::new(scene.clone());
    for command in [Shortcut::Gallery, Shortcut::MotionTuning] {
        assert_eq!(
            ui.input(Input::Shortcut(command)),
            Some(Intent::Shortcut(command))
        );
    }
    assert_eq!(ui.input(Input::Press(3)), None);
    assert_eq!(ui.accessibility()[0].role, Role::Image);
    scene.dialog = Some(Dialog {
        id: 77,
        title: "Discard".into(),
        body: vec![],
    });
    scene.shortcuts.clear();
    ui.update(scene);
    assert_eq!(ui.input(Input::Shortcut(Shortcut::Gallery)), None);
}

#[test]
fn gallery_sheet_does_not_expose_background_controls_and_reports_real_progress() {
    let mut scene = Scene::new(vec![Control::new(
        7,
        "Background",
        Kind::Button(Button::Primary),
    )]);
    scene.dialog_style = DialogStyle::Sheet {
        width: 920.,
        height: 660.,
    };
    scene.shortcuts = vec![Shortcut::Gallery];
    scene.dialog = Some(Dialog {
        id: 44,
        title: "Gallery".into(),
        body: vec![
            Control::new(9, "Example", Kind::Progress(0.64)),
            Control::new(10, "Close", Kind::Button(Button::Ghost)),
        ],
    });
    let mut ui = Interface::new(scene);
    assert_eq!(ui.focused(), Some(10));
    assert_eq!(ui.input(Input::Press(7)), None);
    assert_eq!(ui.input(Input::Press(9)), None);
    let accessible = ui.accessibility();
    let item = accessible.iter().find(|v| v.id == 9).unwrap();
    assert_eq!(item.role, Role::Progress);
    assert_eq!(item.value.as_deref(), Some("64%"));
    assert_eq!(
        ui.input(Input::Shortcut(Shortcut::Gallery)),
        Some(Intent::Shortcut(Shortcut::Gallery))
    );
    assert_eq!(ui.input(Input::Key(Key::Escape)), Some(Intent::Dismiss(44)));
}
