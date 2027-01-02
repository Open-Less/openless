//! Main-thread native rendering probe for a graphical test host.
//! The OS window stays hidden and never requests foreground focus.
use futures::{StreamExt, channel::mpsc};
use openless_desktop_ui_kit::*;
use std::{thread, time::Duration};

fn page(theme: Theme, scale: f32) -> Scene {
    let mut scene = Scene::new(vec![
        Control::new(
            1,
            "名称",
            Kind::TextInput {
                value: "中文输入".into(),
                placeholder: "请输入".into(),
            },
        ),
        Control::new(
            2,
            "城市",
            Kind::Dropdown {
                choices: vec!["南京".into(), "北京".into()],
                selected: Some(0),
            },
        ),
        Control::new(
            3,
            "选项",
            Kind::Section {
                expanded: true,
                children: vec![
                    Control::new(4, "记录", Kind::Row("语音识别测试".repeat(80))),
                    Control::new(5, "已完成", Kind::Tag(Tone::Success)),
                ],
            },
        ),
        Control::new(
            6,
            "播放",
            Kind::Playback {
                playing: false,
                position_ms: 1200,
                duration_ms: 3000,
            },
        ),
        Control::new(7, "正在加载", Kind::Skeleton),
        Control::new(8, "空", Kind::Empty("请添加内容".into())),
        Control::new(9, "已保存", Kind::Toast(Tone::Success)),
    ]);
    scene.theme = theme;
    scene.scale = Scale::new(scale);
    scene.dialog = Some(Dialog {
        id: 10,
        title: "测试".into(),
        body: vec![
            Control::new(11, "继续", Kind::Button(Button::Primary)),
            Control::new(12, "删除", Kind::Button(Button::Destructive)).disabled(),
        ],
    });
    scene
}

fn main() -> Result<(), String> {
    let (tx, mut rx) = mpsc::unbounded();
    let driver = thread::spawn(move || {
        thread::sleep(Duration::from_millis(180));
        let mut next = page(Theme::Dark, 1.25);
        next.dialog = None;
        tx.unbounded_send(next).unwrap();
        thread::sleep(Duration::from_millis(140));
        tx.unbounded_send(page(Theme::Light, 1.)).unwrap();
        thread::sleep(Duration::from_millis(120));
    });
    let result = run(
        WindowStyle::Native {
            title: "OpenLess".into(),
            visible: false,
        },
        page(Theme::Light, 1.),
        |_| panic!("hidden window accepted user input"),
        async move || rx.next().await,
    );
    driver.join().unwrap();
    result
}
