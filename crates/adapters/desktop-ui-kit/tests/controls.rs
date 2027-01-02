use openless_desktop_ui_kit::*;

fn controls() -> Scene {
    Scene::new(vec![
        Control::new(1, "删除", Kind::Button(Button::Destructive)).disabled(),
        Control::new(
            2,
            "搜索",
            Kind::Dropdown {
                choices: vec!["大阪".into(), "北京".into(), "南京".into()],
                selected: None,
            },
        ),
        Control::new(
            3,
            "高级",
            Kind::Section {
                expanded: false,
                children: vec![Control::new(4, "快捷键", Kind::Row("⌘K".into()))],
            },
        ),
        Control::new(
            5,
            "播放",
            Kind::Playback {
                playing: false,
                position_ms: 100,
                duration_ms: 3000,
            },
        ),
    ])
}

#[test]
fn filtering_uses_committed_text_and_preserves_the_original_choice_index() {
    let mut ui = Interface::new(controls());
    assert_eq!(ui.input(Input::Press(1)), None);
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(2));
    ui.input(Input::Edit(2, "京".into()));
    assert_eq!(ui.options(), [(1, "北京"), (2, "南京")]);
    ui.input(Input::Key(Key::Down));
    assert_eq!(ui.input(Input::Key(Key::Enter)), Some(Intent::Select(2, 2)));
    assert!(ui.options().is_empty());
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.input(Input::Key(Key::Space)), Some(Intent::Activate(3)));
    assert_eq!(
        ui.accessibility()
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        [1, 2, 3, 5]
    );
    let mut expanded = controls();
    if let Kind::Section { expanded, .. } = &mut expanded.body[2].kind {
        *expanded = true;
    }
    ui.update(expanded);
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(4));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(
        ui.input(Input::Key(Key::Right)),
        Some(Intent::Seek(5, 3000))
    );
    assert_eq!(ui.input(Input::Key(Key::Space)), Some(Intent::Activate(5)));
}

#[test]
fn dialog_traps_keyboard_and_restores_focus_without_activating_background() {
    let mut ui = Interface::new(controls());
    ui.input(Input::Press(3));
    let mut modal = controls();
    modal.dialog = Some(Dialog {
        id: 6,
        title: "编辑".into(),
        body: vec![
            Control::new(
                7,
                "姓名",
                Kind::TextInput {
                    value: String::new(),
                    placeholder: "输入".into(),
                },
            ),
            Control::new(8, "完成", Kind::Button(Button::Primary)),
        ],
    });
    ui.update(modal);
    assert_eq!(ui.focused(), Some(7));
    assert_eq!(ui.input(Input::Press(3)), None);
    assert_eq!(
        ui.input(Input::Edit(7, "测试".into())),
        Some(Intent::Edit(7, "测试".into()))
    );
    ui.input(Input::Key(Key::BackTab));
    assert_eq!(ui.focused(), Some(8));
    assert_eq!(ui.input(Input::Key(Key::Enter)), Some(Intent::Activate(8)));
    assert_eq!(ui.input(Input::Key(Key::Escape)), Some(Intent::Dismiss(6)));
    ui.update(controls());
    assert_eq!(ui.focused(), Some(3));
    let items = ui.accessibility();
    assert!(items[0].disabled);
    assert!(items[2].focused);
    assert_eq!(items[2].expanded, Some(false));
    assert_eq!(items[2].name, "高级");
}

#[test]
fn feedback_is_announced_and_loading_and_noninteractive_content_are_skipped() {
    let mut ui = Interface::new(Scene::new(vec![
        Control::new(10, "新建", Kind::Tag(Tone::Accent)),
        Control::new(11, "加载中", Kind::Skeleton),
        Control::new(12, "暂无内容", Kind::Empty("添加项目".into())),
        Control::new(13, "已保存", Kind::Toast(Tone::Success)),
    ]));
    let tree = ui.accessibility();
    assert_eq!(tree[1].role, Role::Progress);
    assert_eq!(tree[3].role, Role::Status);
    assert_eq!(tree[3].name, "已保存");
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(13));
    assert_eq!(ui.input(Input::Key(Key::Space)), Some(Intent::Dismiss(13)));
}

#[test]
fn palette_and_scale_preserve_the_desktop_control_metrics() {
    let light = Theme::Light.palette();
    let dark = Theme::Dark.palette();
    assert_eq!(
        (light.background, light.ink, light.accent),
        (0xffffff, 0x09090b, 0x2563eb)
    );
    assert_eq!(
        (dark.background, dark.ink, dark.accent),
        (0x1c1c1f, 0xfafafa, 0x3b82f6)
    );
    assert_eq!(Scale::new(1.5).points(tokens::CONTROL_HEIGHT), 51.);
    assert_eq!(Scale::new(2.).points(tokens::RADIUS_MD), 24.);
}

#[test]
fn closing_search_preserves_the_selected_value_and_does_not_dismiss_the_dialog() {
    let mut scene = Scene::new(vec![]);
    scene.dialog = Some(Dialog {
        id: 10,
        title: "城市".into(),
        body: controls().body,
    });
    let mut ui = Interface::new(scene);
    assert_eq!(ui.focused(), Some(2));
    ui.input(Input::Edit(2, "不存在".into()));
    assert!(ui.options().is_empty());
    assert_eq!(ui.input(Input::Key(Key::Enter)), None);
    assert_eq!(ui.input(Input::Key(Key::Escape)), None);
    assert_eq!(ui.input(Input::Key(Key::Escape)), Some(Intent::Dismiss(10)));
}

#[test]
fn removing_an_editor_during_a_search_never_reuses_its_query_or_commits_to_another_field() {
    let mut ui = Interface::new(controls());
    ui.input(Input::Edit(2, "京".into()));
    let mut next = controls();
    next.body[1].id = 9;
    ui.update(next);
    assert_eq!(ui.focused(), Some(9));
    assert!(ui.options().is_empty());
    assert_eq!(ui.input(Input::Choose(2, 1)), None);
    assert_eq!(ui.input(Input::Key(Key::Enter)), None);
    assert_eq!(ui.options().len(), 3);
}
