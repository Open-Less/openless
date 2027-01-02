//! Run only in an isolated native test application. Uses synthetic content and exits automatically.
use futures::{StreamExt, channel::mpsc};
use openless_desktop_ui_kit::*;
use std::{thread, time::Duration};

fn view(overlay: bool, label: &str) -> Vec<WindowScene> {
    let mut scene = Scene::new(vec![Control::new(
        11,
        "",
        Kind::Group(
            Axis::Row,
            vec![
                Control::new(
                    12,
                    "",
                    Kind::Group(
                        Axis::Column,
                        vec![
                            Control::new(
                                13,
                                "OpenLess",
                                Kind::Text(TextStyle {
                                    size: 21.,
                                    weight: Weight::Bold,
                                    ..Default::default()
                                }),
                            ),
                            Control::new(
                                14,
                                "历史记录",
                                Kind::IconButton {
                                    icon: "history".into(),
                                    active: true,
                                    icon_only: false,
                                    variant: Button::Ghost,
                                },
                            ),
                            Control::new(
                                15,
                                "偏好设置",
                                Kind::IconButton {
                                    icon: "settings".into(),
                                    active: false,
                                    icon_only: false,
                                    variant: Button::Ghost,
                                },
                            ),
                        ],
                    ),
                )
                .layout(Layout {
                    background: Some(0xf0f0f1),
                    width: Some(226.),
                    padding: [12.; 4],
                    gap: 8.,
                    ..Default::default()
                }),
                Control::new(
                    16,
                    "",
                    Kind::Group(
                        Axis::Column,
                        vec![
                            Control::new(
                                17,
                                label,
                                Kind::Text(TextStyle {
                                    size: 22.,
                                    weight: Weight::Semibold,
                                    ..Default::default()
                                }),
                            ),
                            Control::new(
                                18,
                                "测试",
                                Kind::TextInput {
                                    value: "".into(),
                                    placeholder: "输入汉字".into(),
                                },
                            ),
                            Control::new(
                                19,
                                "密钥",
                                Kind::Password {
                                    value: "synthetic".into(),
                                    placeholder: "".into(),
                                },
                            ),
                            Control::new(
                                20,
                                "语言",
                                Kind::Dropdown {
                                    choices: vec!["中文".into(), "日本語".into()],
                                    selected: Some(0),
                                },
                            ),
                            Control::new(21, "启用录音", Kind::Toggle(true)),
                            Control::new(
                                22,
                                "试音",
                                Kind::Meter(vec![0, 300, 600, 900, 600, 300, 0]),
                            )
                            .layout(Layout {
                                height: Some(36.),
                                ..Default::default()
                            }),
                            Control::new(23, "完成", Kind::Button(Button::Primary)),
                            Control::new(24, "不可用", Kind::Button(Button::Secondary)).disabled(),
                            Control::new(25, "已就绪", Kind::Toast(Tone::Success)),
                        ],
                    ),
                )
                .layout(Layout {
                    grow: true,
                    scroll: true,
                    padding: [24.; 4],
                    gap: 14.,
                    ..Default::default()
                }),
            ],
        ),
    )]);
    scene.accessibility_labels = AccessibilityLabels {
        enabled: "已启用".into(),
        disabled: "已关闭".into(),
        playing: "播放中".into(),
        paused: "暂停".into(),
    };
    scene.focus = Some(18);
    let mut windows = vec![WindowScene {
        id: 1,
        style: WindowStyle::Native {
            title: "OpenLess Multiwindow Probe".into(),
            visible: true,
        },
        placement: Some(Placement::Centered([780., 530.])),
        activate: false,
        scene,
    }];
    if overlay {
        let scene = Scene::new(vec![Control::new(
            18,
            "正在录音",
            Kind::Button(Button::Primary),
        )]);
        windows.push(WindowScene {
            id: 2,
            style: WindowStyle::Overlay {
                input_regions: vec![[0., 0., 116., 34.]],
            },
            placement: Some(Placement::Bottom {
                size: [116., 36.],
                inset: 90.,
            }),
            activate: false,
            scene,
        });
    }
    windows
}

fn main() -> Result<(), String> {
    let (tx, mut rx) = mpsc::unbounded();
    let driver = thread::spawn(move || {
        for (show, label) in [(false, "更新"), (true, "重新打开"), (false, "关闭浮层")] {
            thread::sleep(Duration::from_millis(850));
            tx.unbounded_send(view(show, label)).unwrap();
        }
        thread::sleep(Duration::from_millis(550));
    });
    let result = run_windows(
        view(true, "历史记录"),
        |event| match event {
            WindowEvent::Input(id, Intent::Edit(field, value)) => {
                eprintln!("commit {id}/{field}: {} characters", value.chars().count())
            }
            WindowEvent::Input(id, intent) => eprintln!("input {id} {intent:?}"),
            WindowEvent::Viewport(id, size) => eprintln!("viewport {id} {size:?}"),
            WindowEvent::CloseRequested(id) => eprintln!("close requested {id}"),
            WindowEvent::Active(id, active) => eprintln!("active {id} {active}"),
            WindowEvent::Appearance(..) => (),
            WindowEvent::QuitRequested => eprintln!("quit requested"),
            WindowEvent::Reopen => eprintln!("reopened"),
        },
        async move || rx.next().await,
    );
    driver.join().unwrap();
    result
}
