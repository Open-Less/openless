//! Exercise real wheel and menu input on the isolated history fixture.
use super::*;

fn seed_record(r: &mut openless_core::DictationSession, case: &str) {
    r.id = format!("history-probe-{case}");
    r.final_text = "确认时间和地点，再发给项目组。".into();
    r.raw_transcript = if case == "copies" {
        "会议记录请对照以下材料。".into()
    } else {
        let mut body: String = (1..=100)
            .map(|n| format!("第 {n} 行 今天核对收货地点，并把剩下的事项记入周报。\n"))
            .collect();
        body.push_str("识别原文末行 TRANSCRIPT-END-101");
        body
    };
    r.asr_transcript = Some(r.raw_transcript.clone());
    r.references = if case == "transcript" {
        vec![]
    } else {
        (1..=12u32)
            .map(|n| {
                let mut text: String = (1..=12)
                    .map(|i| format!("复制材料 {n} 第 {i} 行，文字应完整显示，可连续滚动阅读。\n"))
                    .collect();
                text.push_str(&format!("第 {n} 段结束 COPY-END-{n:02}"));
                openless_core::types::HistoryReference {
                    sequence: n,
                    kind: openless_core::HistoryReferenceKind::Text,
                    text: Some(text),
                    image_index: None,
                    name: None,
                    url: None,
                    stored_file: None,
                    rendered_token: None,
                    size_bytes: None,
                }
            })
            .collect()
    };
}

impl Tour {
    fn history_wheel(
        &self,
        cx: &mut AsyncApp,
        scroll: &ScrollHandle,
        label: &str,
        dy: f32,
    ) -> Result<()> {
        self.win.update(cx, |_, w, cx| {
            let viewport = scroll.bounds();
            let children: Vec<_> = (0..scroll.children_count())
                .filter_map(|i| scroll.bounds_for_item(i))
                .collect();
            println!(
                "history {label} viewport={viewport:?} offset={:?} max={:?} children={children:?}",
                scroll.offset(),
                scroll.max_offset()
            );
            let limit = scroll.max_offset().height;
            let moved = -scroll.offset().y;
            assert!(
                limit > viewport.size.height,
                "{label}: long history cannot fit in one viewport"
            );
            if label.ends_with("-middle") {
                assert!(
                    moved > px(0.) && moved < limit,
                    "{label}: the wheel must move the document"
                );
            }
            if dy == 0. {
                assert!(
                    (limit - moved).abs() <= px(1.),
                    "{label}: last line unreachable"
                );
                let last = children.last().expect("document body");
                assert!(last.bottom() - moved <= viewport.bottom() + px(1.));
            } else {
                let position = viewport.center();
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
                w.draw(cx).clear();
                w.dispatch_event(
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position,
                        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                        ..Default::default()
                    }),
                    cx,
                );
                w.draw(cx).clear();
                w.refresh();
            }
        })
    }

    pub(super) async fn history_scroll(&self, cx: &mut AsyncApp) -> Result<()> {
        self.page(cx, Page::History, STANDARD, LIGHT_100)?;
        wait(550).await;
        for case in ["transcript", "copies", "both"] {
            let scroll = self.view.update(cx, |s, cx| {
                seed_record(&mut s.records[0], case);
                s.history.invalidate();
                s.select_record(0, true, cx);
                cx.notify();
                s.history.inspect_document(case != "copies")
            })?;
            self.shot(cx, &format!("{case}-top")).await?;
            self.history_wheel(cx, &scroll, &format!("{case}-top"), -252.)?;
            self.shot(cx, &format!("{case}-middle")).await?;
            self.history_wheel(cx, &scroll, &format!("{case}-middle"), -25000.)?;
            self.shot(cx, &format!("{case}-end")).await?;
            self.history_wheel(cx, &scroll, &format!("{case}-end"), 0.)?;
        }
        self.history_batch(cx).await
    }

    fn history_press(&self, cx: &mut AsyncApp, key: &str) -> Result<()> {
        self.win.update(cx, |_, w, cx| {
            w.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: Keystroke::parse(key).unwrap(),
                    is_held: false,
                }),
                cx,
            );
            w.draw(cx).clear();
            w.refresh();
        })
    }

    async fn history_batch(&self, cx: &mut AsyncApp) -> Result<()> {
        let count = self.view.read_with(cx, |s, _| s.records.len())?;
        self.click(cx, 959., 55.)?;
        self.shot(cx, "history-menu").await?;
        self.history_press(cx, "home")?;
        self.history_press(cx, "enter")?;
        self.shot(cx, "select-originals").await?;
        self.update(cx, |s, _, _| {
            assert_eq!(s.history.selected_sources(), Some(0))
        })?;
        self.click(cx, 307., 198.)?;
        self.shot(cx, "select-all").await?;
        self.update(cx, |s, _, _| {
            assert_eq!(s.history.selected_sources(), Some(count))
        })?;
        self.escape(cx)?;
        wait(400).await;
        self.update(cx, |s, _, _| assert_eq!(s.history.selected_sources(), None))?;
        self.click(cx, 959., 55.)?;
        wait(450).await;
        self.history_press(cx, "end")?;
        self.history_press(cx, "enter")?;
        self.shot(cx, "clear-confirm").await?;
        self.update(cx, |s, _, _| {
            assert!(s.has_dialog(), "Clear must require confirmation")
        })?;
        self.escape(cx)?;
        wait(400).await;
        self.update(cx, |s, _, _| {
            assert!(!s.has_dialog());
            assert_eq!(s.records.len(), count);
        })?;
        Ok(())
    }
}
