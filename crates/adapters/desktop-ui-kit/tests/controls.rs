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

#[test]
fn nested_forms_isolate_secrets_and_route_keyboard_to_visible_children() {
    let form = Control::new(
        1,
        "",
        Kind::Group(
            Axis::Column,
            vec![
                Control::new(2, "账户", Kind::Text(Default::default())),
                Control::new(
                    3,
                    "密钥",
                    Kind::Password {
                        value: "synthetic secret".into(),
                        placeholder: String::new(),
                    },
                ),
                Control::new(4, "启用", Kind::Toggle(true)),
                Control::new(
                    5,
                    "",
                    Kind::Group(
                        Axis::Row,
                        vec![Control::new(6, "确认", Kind::Button(Button::Primary))],
                    ),
                )
                .disabled(),
                Control::new(
                    7,
                    "备注",
                    Kind::Multiline {
                        value: String::new(),
                        placeholder: String::new(),
                        rows: 4,
                    },
                ),
            ],
        ),
    )
    .layout(Layout {
        scroll: true,
        ..Layout::default()
    });
    let mut view = Interface::new(Scene::new(vec![form]));
    view.input(Input::Key(Key::Tab));
    assert_eq!(view.focused(), Some(3));
    let tree = view.accessibility();
    assert!(tree.iter().find(|n| n.id == 3).unwrap().value.is_none());
    assert_eq!(
        view.input(Input::Key(Key::Enter)),
        Some(Intent::Activate(3))
    );
    view.input(Input::Key(Key::Tab));
    assert_eq!(
        view.input(Input::Key(Key::Space)),
        Some(Intent::Activate(4))
    );
    view.input(Input::Key(Key::Tab));
    assert_eq!(view.focused(), Some(7));
    assert_eq!(view.input(Input::Key(Key::Enter)), None);
    assert_eq!(
        view.input(Input::Edit(7, "注音\nかな".into())),
        Some(Intent::Edit(7, "注音\nかな".into()))
    );
    assert_eq!(
        view.input(Input::Key(Key::Escape)),
        Some(Intent::Dismiss(0))
    );
}

#[test]
fn an_interactive_card_has_one_keyboard_stop_and_a_named_action() {
    let card = Control::new(
        22,
        "记录",
        Kind::ActionGroup(
            Axis::Column,
            vec![
                Control::new(23, "摘要", Kind::Text(TextStyle::default())),
                Control::new(24, "音频", Kind::Image("mic".into())),
            ],
        ),
    )
    .layout(Layout {
        height: Some(104.),
        ..Layout::default()
    });
    let mut ui = Interface::new(Scene::new(vec![card]));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.accessibility()[0].role, Role::Button);
    assert_eq!(ui.input(Input::Key(Key::Enter)), Some(Intent::Activate(22)));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(22));
}

#[test]
fn dragging_or_using_arrows_moves_only_between_enabled_rows_of_the_same_list() {
    let row = |id, group| {
        Control::new(id, "渠道", Kind::ActionGroup(Axis::Row, vec![])).layout(Layout {
            reorder: Some(group),
            ..Layout::default()
        })
    };
    let mut ui = Interface::new(Scene::new(vec![
        row(1, 5),
        row(2, 5).disabled(),
        row(3, 5),
        row(4, 6),
    ]));
    assert_eq!(ui.input(Input::Move(1, 4)), None);
    assert_eq!(ui.input(Input::Move(1, 2)), None);
    assert_eq!(ui.input(Input::Move(3, 1)), Some(Intent::Move(3, 1)));
    assert_eq!(ui.input(Input::Key(Key::Up)), Some(Intent::Move(3, 1)));
    assert_eq!(ui.input(Input::Key(Key::Down)), None);
}

#[test]
fn progress_tracks_seek_without_toggling_and_the_calendar_is_one_localized_tab_stop() {
    let mut scene = Scene::new(vec![
        Control::new(
            1,
            "播放",
            Kind::Playback {
                playing: true,
                position_ms: 1000,
                duration_ms: 8000,
            },
        ),
        Control::new(
            2,
            "增益",
            Kind::Slider {
                min: -50,
                max: 50,
                value: 6,
            },
        ),
        Control::new(3, "启用", Kind::Toggle(true)),
        Control::new(
            4,
            "日历",
            Kind::Group(
                Axis::Row,
                (0..14)
                    .map(|index| {
                        Control::new(
                            20 + index as u64,
                            format!("第{}天", index + 1),
                            Kind::CalendarDay { group: 4, index },
                        )
                    })
                    .collect(),
            ),
        ),
        Control::new(5, "结束", Kind::Button(Button::Primary)),
    ]);
    scene.accessibility_labels = AccessibilityLabels {
        enabled: "已启用".into(),
        disabled: "已禁用".into(),
        playing: "播放中".into(),
        paused: "暂停".into(),
    };
    let mut ui = Interface::new(scene);
    assert_eq!(
        ui.input(Input::SeekFraction(1, 0.75)),
        Some(Intent::Seek(1, 6000))
    );
    assert_eq!(
        ui.input(Input::SeekFraction(2, 0.75)),
        Some(Intent::Slide(2, 25))
    );
    assert_eq!(ui.input(Input::Key(Key::Right)), Some(Intent::Slide(2, 7)));
    let tree = ui.accessibility();
    assert!(tree[0].value.as_ref().unwrap().contains("播放中"));
    assert_eq!(tree[2].value.as_deref(), Some("已启用"));
    ui.input(Input::Key(Key::Tab));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(20));
    ui.input(Input::Key(Key::Right));
    assert_eq!(ui.focused(), Some(27));
    ui.input(Input::Key(Key::Down));
    assert_eq!(ui.focused(), Some(28));
    ui.input(Input::Hover(31, true));
    assert_eq!(ui.calendar_label(), Some("第12天"));
    ui.input(Input::Hover(31, false));
    assert_eq!(ui.calendar_label(), Some("第9天"));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(5));
}

#[test]
fn nested_scroll_ancestors_reveal_the_focused_row_without_moving_the_menu() {
    let scroll = Layout {
        scroll: true,
        ..Layout::default()
    };
    let buttons = (1..=80)
        .map(|id| Control::new(id, format!("action {id}"), Kind::Button(Button::Secondary)))
        .collect();
    let group = Control::new(90, "list", Kind::Group(Axis::Column, buttons)).layout(scroll);
    let mut ui = Interface::new(Scene::new(vec![
        Control::new(91, "wrapper", Kind::Group(Axis::Column, vec![group])).layout(scroll),
    ]));
    for _ in 0..55 {
        ui.input(Input::Key(Key::Tab));
    }
    assert_eq!(ui.focus_path(), [(90, 54), (91, 0)]);
}

#[test]
fn activity_metrics_are_keyboard_accessible_and_announce_exact_chart_values() {
    let metric = |id, name, active| {
        Control::new(
            id,
            name,
            Kind::Segment {
                active,
                compact: false,
            },
        )
    };
    let mut controls = Interface::new(Scene::new(vec![
        Control::new(
            1,
            "指标",
            Kind::Segments(vec![
                metric(2, "条数", true),
                metric(3, "字数", false),
                metric(4, "时长", false).disabled(),
            ]),
        ),
        Control::new(
            5,
            "本周",
            Kind::ColumnChart {
                columns: vec![Column {
                    fraction: 0.8,
                    caption: "1.1k".into(),
                    axis: "日".into(),
                    hint: "周日 · 1,113 字".into(),
                }],
                compact: false,
            },
        ),
    ]));
    let items = controls.accessibility();
    assert_eq!(
        items.iter().find(|c| c.name == "条数").unwrap().checked,
        Some(true)
    );
    assert_eq!(
        items
            .iter()
            .find(|c| c.name == "本周")
            .unwrap()
            .value
            .as_deref(),
        Some("周日 · 1,113 字")
    );
    controls.input(Input::Key(Key::Tab));
    assert_eq!(controls.focused(), Some(2));
    assert_eq!(
        controls.input(Input::Key(Key::Right)),
        Some(Intent::Activate(3))
    );
    assert_eq!(controls.input(Input::Key(Key::End)), None);
    assert_eq!(controls.input(Input::Press(4)), None);
    assert_eq!(controls.input(Input::Press(5)), None);
}

#[test]
fn spoken_text_revisions_remain_readable_without_intercepting_the_capsule_action() {
    let capsule = |text: &str| {
        Scene::new(vec![
            Control::new(1, text, Kind::TranscriptRail { font_size: 16. }),
            Control::new(2, "", Kind::Sweep { progress: 0.5 }),
            Control::new(3, "正在润色选区", Kind::Spinner),
            Control::new(4, "取消", Kind::Button(Button::Ghost)),
        ])
    };
    let mut ui = Interface::new(capsule("正在整理"));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(4));
    let revised = format!("{}完成 👩🏽‍💻", "记录".repeat(50));
    ui.update(capsule(&revised));
    assert!(
        ui.accessibility()
            .iter()
            .any(|item| item.role == Role::Text && item.name == revised)
    );
    assert_eq!(ui.input(Input::Press(3)), None);
    assert_eq!(ui.input(Input::Key(Key::Space)), Some(Intent::Activate(4)));
}

#[test]
fn empty_artwork_is_passive_and_only_live_capsule_areas_request_hover() {
    let mut ui = Interface::new(Scene::new(vec![
        Control::new(1, "", Kind::Illustration(Illustration::LockedPacks)),
        Control::new(2, "", Kind::Group(Axis::Row, vec![])).layout(Layout {
            hover_input: true,
            ..Default::default()
        }),
        Control::new(3, "", Kind::Group(Axis::Column, vec![]))
            .layout(Layout {
                hover_input: true,
                ..Default::default()
            })
            .disabled(),
    ]));
    assert_eq!(ui.input(Input::Hover(1, true)), None);
    assert_eq!(ui.input(Input::Press(1)), None);
    assert_eq!(
        ui.input(Input::Hover(2, true)),
        Some(Intent::Hover(2, true))
    );
    assert_eq!(
        ui.input(Input::Hover(2, false)),
        Some(Intent::Hover(2, false))
    );
    assert_eq!(ui.input(Input::Hover(3, true)), None);
}

#[test]
fn imported_svg_is_really_painted_with_its_aspect_ratio_and_no_remote_resources() {
    let svg = |inner: &str| {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 12">{inner}</svg>"#)
    };
    let valid = svg(r##"<rect width="24" height="12" fill="#165bff" />"##);
    let bytes = style_icon_png(valid.as_bytes()).expect("approved artwork");
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .unwrap()
        .to_rgba8();
    assert_eq!(img.dimensions(), (128, 128));
    assert_eq!(img.get_pixel(64, 64).0, [22, 91, 255, 255]);
    assert_eq!(img.get_pixel(64, 14).0[3], 0);
    for unsafe_content in [
        r#"<image href="https://invalid.test/p.png"/>"#,
        r#"<use href="file:///nonexistent.icon"/>"#,
        "<script/>",
        "<foreignObject/>",
        "<animate/>",
    ] {
        assert!(style_icon_png(svg(unsafe_content).as_bytes()).is_none());
    }
    assert!(style_icon_png(&vec![b' '; 256 * 1024 + 1]).is_none());
}

#[test]
fn direct_selection_edits_preserve_whitespace_and_do_not_submit_on_return() {
    use openless_facade::assist::Change;
    let preview = |value: &str| {
        Scene::new(vec![Control::new(
            8,
            "结果",
            Kind::DiffEditor {
                value: value.into(),
                rows: 4,
                changes: vec![
                    Change::Removed("两点".into()),
                    Change::Inserted("三点".into()),
                ],
            },
        )])
    };
    let mut ui = Interface::new(preview("三点"));
    assert_eq!(ui.input(Input::Press(8)), None);
    assert_eq!(ui.focused(), Some(8));
    let text = " 三点半\n见面。 ";
    assert_eq!(
        ui.input(Input::Edit(8, text.into())),
        Some(Intent::Edit(8, text.into()))
    );
    assert_eq!(ui.input(Input::Key(Key::Enter)), None);
    ui.update(preview(text));
    let accessible = &ui.accessibility()[0];
    assert_eq!(accessible.role, Role::TextField);
    assert_eq!(accessible.value.as_deref(), Some(text));
}

#[test]
fn tutorial_timeline_seeks_without_toggling_or_activating_an_inactive_video() {
    let mut ui = Interface::new(Scene::new(vec![
        Control::new(
            51,
            "录音教程",
            Kind::Tutorial {
                clip: TutorialClip::Shortcut,
                paused: true,
                seek: None,
            },
        ),
        Control::new(
            52,
            "播放进度",
            Kind::Timeline {
                position_ms: 0,
                duration_ms: 14750,
            },
        ),
        Control::new(53, "播放", Kind::Button(Button::Ghost)),
    ]));
    assert_eq!(ui.input(Input::Press(51)), None);
    assert_eq!(
        ui.input(Input::SeekFraction(52, 0.5)),
        Some(Intent::Seek(52, 7375))
    );
    assert_eq!(
        ui.input(Input::Key(Key::Right)),
        Some(Intent::Seek(52, 5000))
    );
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.input(Input::Key(Key::Space)), Some(Intent::Activate(53)));
}

#[test]
fn anchored_and_full_size_dialogs_return_focus_to_the_original_trigger() {
    for style in [
        DialogStyle::Popover {
            anchor: 3,
            width: 220.,
        },
        DialogStyle::Pane,
        DialogStyle::Drawer { width: 760. },
        DialogStyle::Confirm,
        DialogStyle::Video,
    ] {
        let mut ui = Interface::new(controls());
        ui.input(Input::Press(3));
        let mut scene = controls();
        scene.dialog_style = style;
        scene.dialog = Some(Dialog {
            id: 11,
            title: "编辑".into(),
            body: vec![Control::new(18, "确认", Kind::Button(Button::Primary))],
        });
        ui.update(scene);
        assert_eq!(ui.focused(), Some(18));
        assert_eq!(ui.input(Input::Press(3)), None);
        assert_eq!(ui.input(Input::Key(Key::Escape)), Some(Intent::Dismiss(11)));
        ui.update(controls());
        assert_eq!(ui.focused(), Some(3));
    }
}

#[test]
fn checkbox_preserves_the_native_label_and_state_when_visible_text_is_separate() {
    let mut ui = Interface::new(Scene::new(vec![
        Control::new(41, "正则表达式", Kind::Checkbox(false)),
        Control::new(42, "替换人名", Kind::Toggle(true)).layout(Layout {
            hide_label: true,
            ..Default::default()
        }),
    ]));
    let tree = ui.accessibility();
    assert_eq!(tree[0].role, Role::Checkbox);
    assert_eq!(tree[0].checked, Some(false));
    assert_eq!((tree[1].name, tree[1].checked), ("替换人名", Some(true)));
    assert_eq!(ui.input(Input::Press(41)), Some(Intent::Activate(41)));
}

#[test]
fn a_collapsed_section_retires_child_actions_focus_and_accessibility_immediately() {
    let scene = |open| {
        Scene::new(vec![
            Control::new(50, "Styles", Kind::ActionGroup(Axis::Row, vec![])).layout(Layout {
                expanded: Some(open),
                ..Default::default()
            }),
            Control::new(
                51,
                "",
                Kind::Group(
                    Axis::Column,
                    vec![Control::new(52, "Marketplace", Kind::Button(Button::Ghost))],
                ),
            )
            .layout(Layout {
                disclosure: Some(Disclosure {
                    expanded: open,
                    extent: 36.,
                }),
                ..Default::default()
            }),
            Control::new(55, "Tools", Kind::Button(Button::Ghost)),
        ])
    };
    let mut ui = Interface::new(scene(true));
    assert_eq!(ui.input(Input::Press(52)), Some(Intent::Activate(52)));
    ui.update(scene(false));
    assert_ne!(ui.focused(), Some(52));
    assert_eq!(ui.input(Input::Press(52)), None);
    let tree = ui.accessibility();
    assert_eq!(tree[0].role, Role::Disclosure);
    assert_eq!(tree[0].expanded, Some(false));
    assert!(!tree.iter().any(|c| c.id == 52));
    ui.input(Input::Press(50));
    ui.input(Input::Key(Key::Tab));
    assert_eq!(ui.focused(), Some(55));
    ui.update(scene(true));
    assert_eq!(ui.input(Input::Press(52)), Some(Intent::Activate(52)));
}

#[test]
fn searchable_record_lists_leave_text_edits_and_dialogs_in_control() {
    let mut scene = controls();
    scene.body.push(Control::new(
        11,
        "Search",
        Kind::TextInput {
            value: String::new(),
            placeholder: "查找".into(),
        },
    ));
    scene.record_list = Some(11);
    let mut ui = Interface::new(scene.clone());
    ui.input(Input::Press(11));
    assert_eq!(
        ui.input(Input::Edit(11, "翻译".into())),
        Some(Intent::Edit(11, "翻译".into()))
    );
    for key in [Key::Space, Key::Left, Key::Right] {
        assert_eq!(ui.input(Input::Key(key)), None);
    }
    for key in [Key::Up, Key::Down, Key::Enter] {
        assert_eq!(ui.focused(), Some(11));
        assert_eq!(
            ui.input(Input::Key(key)),
            Some(Intent::ListKey {
                key,
                searching: true
            })
        );
    }
    assert_eq!(ui.focused(), None);
    for key in [Key::Space, Key::Left, Key::Right, Key::Escape] {
        assert_eq!(
            ui.input(Input::Key(key)),
            Some(Intent::ListKey {
                key,
                searching: false
            })
        );
    }
    ui.input(Input::Press(5));
    assert_eq!(
        ui.input(Input::Key(Key::Right)),
        Some(Intent::ListKey {
            key: Key::Right,
            searching: false
        })
    );
    ui.input(Input::Press(2));
    ui.input(Input::Key(Key::Down));
    assert_eq!(ui.input(Input::Key(Key::Enter)), Some(Intent::Select(2, 1)));
    ui.input(Input::Press(11));
    assert_eq!(
        ui.input(Input::Key(Key::Escape)),
        Some(Intent::ListKey {
            key: Key::Escape,
            searching: true
        })
    );
    assert_eq!(ui.focused(), None);
    scene.dialog = Some(Dialog {
        id: 20,
        title: "保留修改".into(),
        body: vec![Control::new(21, "关闭", Kind::Button(Button::Primary))],
    });
    ui.update(scene);
    assert_eq!(ui.input(Input::Key(Key::Search)), None);
    assert_eq!(ui.input(Input::Key(Key::Space)), Some(Intent::Activate(21)));
    assert_eq!(ui.input(Input::Key(Key::Escape)), Some(Intent::Dismiss(20)));
}

#[test]
fn keyboard_reveals_the_selected_descendant_without_retargeting_search() {
    let scroll = Layout {
        scroll: true,
        ..Default::default()
    };
    let rows = (1..=70)
        .map(|id| Control::new(id, format!("record {id}"), Kind::Row(String::new())))
        .collect();
    let mut list = Scene::new(vec![
        Control::new(
            91,
            "Search",
            Kind::TextInput {
                value: "上周".into(),
                placeholder: "查找".into(),
            },
        ),
        Control::new(92, "Results", Kind::Group(Axis::Column, rows)).layout(scroll),
    ]);
    list.focus = Some(91);
    list.record_list = Some(91);
    let mut ui = Interface::new(list.clone());
    for row in [2, 57, 70, 46, 1] {
        list.reveal = Some(row);
        ui.update(list.clone());
        assert_eq!(ui.focused(), Some(91));
        assert!(ui.focus_path().is_empty());
        assert_eq!(ui.reveal_path(), [(92, (row - 1) as usize)]);
    }
    list.dialog = Some(Dialog {
        id: 110,
        title: "Details".into(),
        body: vec![Control::new(111, "Cancel", Kind::Button(Button::Secondary))],
    });
    ui.update(list);
    assert!(ui.reveal_path().is_empty());
    assert_eq!(ui.focused(), Some(111));
}

#[test]
fn command_routes_are_explicit_per_scene_and_safe_during_modal_input() {
    let mut scene = controls();
    scene.shortcuts = vec![
        Shortcut::Navigate(8),
        Shortcut::New,
        Shortcut::Usage,
        Shortcut::Find,
    ];
    let mut ui = Interface::new(scene.clone());
    for command in [
        Shortcut::Navigate(8),
        Shortcut::New,
        Shortcut::Usage,
        Shortcut::Find,
    ] {
        assert_eq!(
            ui.input(Input::Shortcut(command)),
            Some(Intent::Shortcut(command))
        );
    }
    assert_eq!(ui.input(Input::Shortcut(Shortcut::Navigate(9))), None);
    assert_eq!(ui.input(Input::Shortcut(Shortcut::Save)), None);
    ui.input(Input::Press(2));
    assert_eq!(ui.input(Input::Shortcut(Shortcut::New)), None);
    ui.input(Input::Key(Key::Escape));
    scene.dialog = Some(Dialog {
        id: 20,
        title: "Prompt".into(),
        body: vec![Control::new(
            21,
            "Body",
            Kind::Multiline {
                value: "草稿".into(),
                placeholder: String::new(),
                rows: 8,
            },
        )],
    });
    scene
        .shortcuts
        .extend([Shortcut::Save, Shortcut::CommandEnter]);
    ui.update(scene.clone());
    for command in [Shortcut::Save, Shortcut::CommandEnter] {
        assert_eq!(
            ui.input(Input::Shortcut(command)),
            Some(Intent::Shortcut(command))
        );
    }
    for command in [
        Shortcut::New,
        Shortcut::Usage,
        Shortcut::Navigate(8),
        Shortcut::Find,
    ] {
        assert_eq!(ui.input(Input::Shortcut(command)), None);
    }
    assert_eq!(ui.input(Input::Key(Key::Search)), None);
    scene.shortcuts.clear();
    ui.update(scene);
    assert_eq!(ui.input(Input::Shortcut(Shortcut::CommandEnter)), None);
    assert_eq!(ui.focused(), Some(21));
}
