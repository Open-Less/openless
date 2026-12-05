use gpui_kit::component::{
    Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    pagination::Pagination,
};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, FontWeight, IntoElement, Render, Window,
    div, prelude::*, px, rgb,
};

use crate::{Demo, Entry};

const INK: u32 = 0x09090b;
const MUTED: u32 = 0x52525b;
const LINE: u32 = 0xe4e4e7;
const WHITE: u32 = 0xffffff;
const SIDEBAR: u32 = 0xf0f0f1;
const BLUE: u32 = 0x2563eb;
const PAGE_SIZE: usize = 6;
const ACTIVITY: [u32; 30] = [
    2, 9, 5, 0, 8, 12, 4, 4, 8, 10, 6, 2, 0, 13, 7, 8, 9, 3, 11, 5, 1, 5, 11, 8, 9, 5, 13, 10, 6, 6,
];

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Overview,
    History,
}

pub struct Overview {
    model: Entity<Demo>,
    page: Page,
    history_page: usize,
    period: usize,
    metric: usize,
}

impl Overview {
    pub fn new(model: Entity<Demo>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            page: Page::Overview,
            history_page: 1,
            period: 7,
            metric: 0,
        }
    }

    fn nav(&self, narrow: bool, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .when(!narrow, |nav| nav.flex_col())
            .children(
                [
                    (Page::Overview, "概览", "layout-dashboard"),
                    (Page::History, "历史记录", "list-clock"),
                ]
                .into_iter()
                .map(|(page, label, icon)| {
                    Button::new(label)
                        .small()
                        .ghost()
                        .icon(asset_icon(icon, 15.))
                        .label(label)
                        .selected(self.page == page)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.page = page;
                            cx.notify();
                        }))
                }),
            )
    }

    fn dashboard(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
        let history = &self.model.read(cx).history;
        let today = history.iter().filter(|row| row.today);
        let records_today = today.clone().count();
        let chars_today: usize = today.clone().map(|row| row.text.chars().count()).sum();
        let total_seconds: f64 = today.map(|row| row.seconds).sum();
        let average = if records_today == 0 {
            0.
        } else {
            total_seconds / records_today as f64
        };
        let metrics = [
            (
                "hash",
                "今日字数",
                chars_today.to_string(),
                format!("{records_today} 段"),
            ),
            (
                "mic",
                "今日总时长",
                format!("{total_seconds:.1} 秒"),
                String::new(),
            ),
            (
                "clock",
                "平均段落",
                format!("{average:.1} 秒"),
                "今日均值".into(),
            ),
            (
                "bolt",
                "累计记录",
                history.len().to_string(),
                "本机存档 (上限 200)".into(),
            ),
        ];
        let columns = if width >= 640. { 4 } else { 2 };
        let mut dashboard = div().flex().flex_col().gap_2();
        for row in metrics.chunks(columns) {
            dashboard = dashboard.child(div().flex().gap_2().children(row.iter().map(
                |(icon, label, value, trend)| {
                    card()
                        .flex_1()
                        .min_w_0()
                        .p_3()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(asset_icon(icon, 13.))
                                .child(*label),
                        )
                        .child(
                            div()
                                .text_xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(value.clone()),
                        )
                        .child(
                            div()
                                .min_h(px(16.))
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(trend.clone()),
                        )
                },
            )));
        }

        let recent = card()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("最近识别"),
                    )
                    .child(
                        Button::new("all-history")
                            .small()
                            .ghost()
                            .label("全部记录 →")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.page = Page::History;
                                this.history_page = 1;
                                cx.notify();
                            })),
                    ),
            )
            .children(
                history
                    .iter()
                    .take(4)
                    .enumerate()
                    .map(|(index, record)| history_row(index, record)),
            );
        let lower = div()
            .flex()
            .gap_2()
            .when(width < 680., |row| row.flex_col())
            .child(self.chart(cx))
            .child(recent);
        dashboard.child(lower).child(heatmap(width))
    }

    fn chart(&self, cx: &Context<Self>) -> impl IntoElement {
        let options = div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .children([(7, "近 7 天"), (30, "近 30 天")].into_iter().map(
                        |(period, label)| {
                            Button::new(label)
                                .small()
                                .ghost()
                                .label(label)
                                .selected(self.period == period)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.period = period;
                                    cx.notify();
                                }))
                        },
                    )),
            )
            .child(
                div().flex().gap_1().children(
                    ["条数", "字数", "时长"]
                        .into_iter()
                        .enumerate()
                        .map(|(metric, label)| {
                            Button::new(label)
                                .small()
                                .ghost()
                                .label(label)
                                .selected(self.metric == metric)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.metric = metric;
                                    cx.notify();
                                }))
                        }),
                ),
            );
        let series = &ACTIVITY[ACTIVITY.len() - self.period..];
        let (factor, unit) = [(1, " 条"), (27, " 字"), (8, " 秒")][self.metric];
        let total = series.iter().sum::<u32>() * factor;
        let chart = div()
            .flex()
            .items_end()
            .gap(px(3.))
            .h(px(146.))
            .border_b_1()
            .border_color(rgb(LINE))
            .children(series.iter().map(|value| {
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(*value as f32 * 10. + 2.))
                    .rounded_t_md()
                    .bg(rgb(BLUE))
            }));
        card()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_2()
            .child(options)
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{total}{unit}")),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                "日均 {:.1}{unit}",
                total as f32 / self.period as f32
            )))
            .child(chart)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(format!("{} 天前", self.period - 1))
                    .child("今天"),
            )
    }

    fn history(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
        let history = &self.model.read(cx).history;
        let total_pages = history.len().div_ceil(PAGE_SIZE).max(1);
        let page = self.history_page.min(total_pages);
        let start = PAGE_SIZE * (page - 1);
        let view = cx.entity().downgrade();
        let pagination = Pagination::new("history-pagination")
            .small()
            .current_page(page)
            .total_pages(total_pages)
            .visible_pages(if width < 580. { 3 } else { 5 })
            .on_click(move |page, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.history_page = *page;
                    cx.notify();
                });
            });
        let pagination = if width < 440. {
            pagination.compact()
        } else {
            pagination
        };
        card()
            .overflow_hidden()
            .children(
                history
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(PAGE_SIZE)
                    .map(|(index, entry)| history_row(index, entry)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "第 {page} / {total_pages} 页 · 共 {} 条",
                        history.len()
                    )))
                    .child(pagination),
            )
    }
}

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let window_width = f32::from(window.viewport_size().width);
        let narrow = window_width < 740.;
        let width = window_width - if narrow { 32. } else { 200. };
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pb_2()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match self.page {
                        Page::Overview => "今日概览",
                        Page::History => "历史记录",
                    }),
            )
            .when(self.page == Page::Overview, |header| {
                header.child(
                    div()
                        .flex()
                        .gap_3()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(service("语音识别", "mic"))
                        .child(service("文字处理", "sparkles")),
                )
            });
        let content: AnyElement = match self.page {
            Page::Overview => self.dashboard(width, cx).into_any_element(),
            Page::History => self.history(width, cx).into_any_element(),
        };
        let sidebar = div()
            .flex()
            .flex_shrink_0()
            .gap_4()
            .bg(rgb(SIDEBAR))
            .p_3()
            .when(narrow, |side| {
                side.flex_wrap()
                    .items_center()
                    .justify_between()
                    .border_b_1()
            })
            .when(!narrow, |side| side.flex_col().w(px(168.)).border_r_1())
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("OpenLess"),
            )
            .child(self.nav(narrow, cx));
        div()
            .flex()
            .size_full()
            .bg(rgb(WHITE))
            .text_color(rgb(INK))
            .when(narrow, |root| root.flex_col())
            .child(sidebar)
            .child(
                div()
                    .id("page-scroll")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_3()
                    .child(header)
                    .child(content)
                    .child(
                        div()
                            .pt_3()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(self.model.read(cx).status.clone()),
                    ),
            )
    }
}

fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(20.))
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(WHITE))
}

fn asset_icon(name: &str, size: f32) -> Icon {
    Icon::default()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
}

fn service(label: &'static str, icon: &str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(asset_icon(icon, 14.))
        .child(label)
        .child(div().size(px(6.)).rounded_full().bg(rgb(0x16a34a)))
}

fn history_row(index: usize, entry: &Entry) -> impl IntoElement {
    let text = entry.text;
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(rgb(0xf4f4f5))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().child(text))
                .child(
                    div()
                        .mt_1()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(format!("{} · {}", entry.time, entry.status)),
                ),
        )
        .child(
            Button::new(("copy-record", index))
                .small()
                .ghost()
                .icon(IconName::Copy)
                .tooltip("复制")
                .on_click(move |_, _, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.into()))
                }),
        )
}

fn heatmap(width: f32) -> impl IntoElement {
    let all_weeks = 53;
    let weeks = (((width - 48.) / 13.) as usize).clamp(7, all_weeks);
    let colors = [0xf4f4f5, 0xdbeafe, 0x93c5fd, 0x60a5fa, BLUE];
    let grid = div()
        .flex()
        .gap(px(3.))
        .children((all_weeks - weeks..all_weeks).map(|week| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .children((0..7).map(move |day| {
                    let seed = week * 7 + day;
                    let level = (seed * 73 + seed * seed / 13) % 9;
                    div()
                        .size(px(10.))
                        .rounded_sm()
                        .bg(rgb(colors[level.saturating_sub(4)]))
                }))
        }));
    let months = [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ];
    let visible_months = weeks.div_ceil(5);
    card()
        .p_4()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("年度活动"),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("今年")
                        .child("168 活跃天数")
                        .child("13 单日最多")
                        .child("4.8 日均"),
                ),
        )
        .child(
            div()
                .w(px(weeks as f32 * 13. - 3.))
                .flex()
                .justify_between()
                .text_xs()
                .text_color(rgb(MUTED))
                .children(months.into_iter().skip(months.len() - visible_months)),
        )
        .child(grid)
}
