//! Real GPUI layout and input probes for the existing hidden-window test.
use super::{
    ListDeleteCollapse, OdometerNumber, OverlayScroll, Palette, Popconfirm, ScrollbarVisibility,
    SemanticText, StreamingText, popconfirm_focused,
};
use crate::{
    Desktop,
    access::{Accessible, Choice, Menu, MenuTrigger, menu_key},
    shell::{SIDEBAR_WIDTH_DP, Workspace},
    widgets::{col, dp},
};
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

struct PackFixture {
    workspace: Entity<Workspace>,
    cells: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Render for PackFixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        w.set_rem_size(px(16.));
        let cells = self.cells.clone();
        let page = self.workspace.update(cx, |s, cx| {
            s.styles_page_with_grid(w, cx, |grid| {
                grid.on_children_prepainted(move |children, _, _| {
                    *cells.borrow_mut() = children.to_vec();
                })
            })
        });
        col()
            .size_full()
            .pt(dp(38.))
            .pb(dp(24.))
            .pl(dp(SIDEBAR_WIDTH_DP + 24.))
            .child(page)
    }
}

struct RoutingSplitFixture {
    workspace: Entity<Workspace>,
    panes: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Render for RoutingSplitFixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        w.set_rem_size(px(16.));
        let panes = self.panes.clone();
        let body = self.workspace.update(cx, |s, cx| {
            s.routing_split_for_selftest(w, cx, |row| {
                row.on_children_prepainted(move |children, _, _| {
                    *panes.borrow_mut() = children.to_vec();
                })
            })
        });
        col()
            .size_full()
            .pt(dp(24.))
            .pb(dp(24.))
            .pl(dp(SIDEBAR_WIDTH_DP + 24.))
            .pr(dp(24.))
            .child(body)
    }
}

fn exercise_routing_split(desktop: Arc<Desktop>, cx: &mut App) {
    use openless_core::app_style_routing::{AppStyleAssignment, query::RouteTarget};

    let workspace = cx.new(|cx| Workspace::new(desktop, Default::default(), cx));
    let panes = Rc::new(RefCell::new(Vec::new()));
    let window: AnyWindowHandle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(1160.), px(780.)),
                ))),
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                w.set_rem_size(px(16.));
                let fixture = cx.new(|_| RoutingSplitFixture {
                    workspace: workspace.clone(),
                    panes: panes.clone(),
                });
                cx.new(|cx| gpui_component::Root::new(fixture, w, cx))
            },
        )
        .expect("open hidden Auto Style split fixture")
        .into();

    workspace.update(cx, |s, cx| {
        s.size = size(1160., 780.);
        s.lang = crate::locale::Language::new("zh-CN");
        s.prefs.theme_mode = openless_core::shared_types::ThemeMode::Light;
        s.prefs.stacked_row_layout = false;
        s.styles = openless_core::builtin_style_packs();
        let core = &s.desktop.core;
        core.seed_app_style_catalog(include_bytes!("../../assets/app-catalog.json"))
            .expect("seed app catalog");
        for (cat, pack) in [
            ("coding", "builtin.light"),
            ("chat", "builtin.light"),
            ("email", "builtin.formal"),
            ("office", "builtin.formal"),
        ] {
            core.set_app_style_assignment(AppStyleAssignment::Category {
                category: cat.into(),
                style_pack_id: Some(pack.into()),
            })
            .expect("set category style");
        }
        let snapshot = core.app_style_routing().expect("routing snapshot");
        s.seed_routes_for_selftest(snapshot, cx);
        s.packs.route_selected = Some(RouteTarget::Category("coding".into()));
        s.go(crate::shell::Page::Rules, cx);
        cx.notify();
    });

    window
        .update(cx, |_, w, cx| {
            w.draw(cx).clear();
            let measured = panes.borrow().clone();
            assert_eq!(measured.len(), 2, "wide layout must have left and right panes");
            let (left, right) = (measured[0], measured[1]);
            assert!(left.size.width >= px(250.), "left list width {left:?}");
            assert!(right.size.width >= px(300.), "right detail width {right:?}");
            assert!(left.right() < right.left(), "left pane must sit left of right pane without overlap: {left:?} vs {right:?}");
            assert_eq!(left.top(), right.top(), "panes aligned at top: {left:?} {right:?}");
            assert!(left.size.height > px(200.), "pane height {left:?}");
            println!("PASS Auto Style wide master-detail real bounds: left={left:?} right={right:?}");
        })
        .expect("measure wide Auto Style panes");

    // Switching selection to an explicit app updates the right pane without losing Split geometry.
    workspace.update(cx, |s, cx| {
        let app_target = s
            .desktop
            .core
            .app_style_routing()
            .ok()
            .and_then(|r| r.catalog.clients.first().map(|c| c.id.clone()))
            .map(RouteTarget::App);
        s.packs.route_selected = app_target;
        cx.notify();
    });
    window
        .update(cx, |_, w, cx| {
            w.draw(cx).clear();
            let measured = panes.borrow().clone();
            assert_eq!(measured.len(), 2);
            assert!(measured[0].right() < measured[1].left());
        })
        .expect("draw app selection detail");

    // Narrow width switches to a single-pane list (no two-pane split).
    workspace.update(cx, |s, cx| {
        s.size = size(740., 640.);
        s.packs.route_detail_open = false;
        cx.notify();
    });
    panes.borrow_mut().clear();
    window
        .update(cx, |_, w, cx| {
            w.draw(cx).clear();
            assert!(
                panes.borrow().is_empty(),
                "narrow width must render single-pane list, not split row"
            );
        })
        .expect("draw narrow Auto Style list");
    workspace.update(cx, |s, cx| {
        s.packs.route_detail_open = true;
        cx.notify();
    });
    window
        .update(cx, |_, w, cx| {
            w.draw(cx).clear();
        })
        .expect("draw narrow Auto Style detail");

    window
        .update(cx, |_, w, _| w.remove_window())
        .expect("close Auto Style fixture");
    println!("PASS Auto Style narrow list -> detail drill-down and selection updates");
}

fn exercise_pack_grid(desktop: Arc<Desktop>, cx: &mut App) {
    let workspace = cx.new(|cx| Workspace::new(desktop, Default::default(), cx));
    for (width, height, columns) in [(760., 520., 1), (1000., 700., 2), (1240., 740., 3)] {
        workspace.update(cx, |s, _| {
            s.size = size(width, height);
            s.lang = crate::locale::Language::new("zh-CN");
            s.styles = openless_core::builtin_style_packs();
            s.prefs.stacked_row_layout = false;
            s.changed = std::time::Instant::now() - std::time::Duration::from_secs(1);
        });
        let cells = Rc::new(RefCell::new(Vec::new()));
        let window: AnyWindowHandle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Point::default(),
                        size(px(width), px(height)),
                    ))),
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |w, cx| {
                    w.set_rem_size(px(16.));
                    let fixture = cx.new(|_| PackFixture {
                        workspace: workspace.clone(),
                        cells: cells.clone(),
                    });
                    cx.new(|cx| gpui_component::Root::new(fixture, w, cx))
                },
            )
            .expect("open hidden Styles fixture")
            .into();
        window
            .update(cx, |_, w, cx| {
                w.draw(cx).clear();
                let bounds = cells.borrow().clone();
                assert_eq!(bounds.len(), 5, "four built-in packs and the add tile");
                for (index, card) in bounds.iter().enumerate() {
                    assert!(
                        card.size.width > px(0.) && card.size.height >= px(236.),
                        "{width} card {index} {card:?}"
                    );
                    assert!(card.right() <= px(width - 24.), "right inset {card:?}");
                    if index >= columns {
                        assert!(
                            card.top() >= bounds[index - columns].bottom() + px(15.),
                            "collapsed grid {bounds:?}"
                        );
                    }
                    if index % columns != 0 {
                        assert!(card.left() >= bounds[index - 1].right() + px(15.));
                        assert_eq!(card.top(), bounds[index - 1].top());
                    }
                }
                assert!(
                    bounds[4].size.height < px(350.),
                    "add tile stretched {bounds:?}"
                );
                let mut visible = [false; 5];
                for _ in 0..24 {
                    for (seen, card) in visible.iter_mut().zip(cells.borrow().iter()) {
                        *seen |= card.center().y >= bounds[0].top()
                            && card.center().y < px(height - 24.);
                    }
                    if visible.iter().all(|seen| *seen) {
                        break;
                    }
                    w.dispatch_event(
                        PlatformInput::ScrollWheel(ScrollWheelEvent {
                            position: point(px(width * 0.65), px(height - 64.)),
                            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
                            ..Default::default()
                        }),
                        cx,
                    );
                    w.draw(cx).clear();
                }
                assert_eq!(
                    visible, [true; 5],
                    "{width}: unreachable card centres {bounds:?}"
                );
                println!(
                    "PASS Styles {width}x{height}, {columns} columns, 4 packs + add tile {bounds:?}"
                );
                w.remove_window();
            })
            .expect("measure Styles grid");
    }
}

#[derive(Default)]
struct Probe {
    scroll: ScrollHandle,
    natural: ScrollHandle,
    expanded: Cell<bool>,
    deletes: Cell<usize>,
    selection: Cell<Option<usize>>,
    trigger: Cell<Bounds<Pixels>>,
    menu: Cell<Bounds<Pixels>>,
    filters: [Cell<usize>; 2],
    segments: [Cell<[Bounds<Pixels>; 2]>; 2],
}

struct Fixture {
    probe: Rc<Probe>,
    focus: FocusHandle,
}

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let expanded = self.probe.expanded.get();
        let mut p = Palette::new(false);
        p.scrollbar_visibility = if expanded {
            ScrollbarVisibility::Hidden
        } else {
            ScrollbarVisibility::Always
        };
        let rows = col().children((0..20).map(|_| div().w_full().h(px(40.)).flex_shrink_0()));
        let natural =
            col().child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .h(px(if expanded { 220. } else { 48. })),
            );
        let delete = self.probe.clone();
        let bubble = Popconfirm::new(
            "confirm",
            p,
            p.button("delete", "Delete"),
            "Delete this local item?",
            "Delete",
            "Cancel",
            move |_, _, _| delete.deletes.set(delete.deletes.get() + 1),
        );
        let select = cx.weak_entity();
        let menu = Menu {
            id: "test-picker".into(),
            name: "Test picker".into(),
            palette: p,
            trigger: MenuTrigger::Select {
                label: "Item 0".into(),
                leading_icon: None,
                fill: true,
                bg: None,
            },
            anchor: Menu::DEFAULT_ANCHOR,
            search_placeholder: "Search".into(),
            empty_label: "Empty".into(),
            empty_query_label: "No results".into(),
            choices: (0..18)
                .map(|i| Choice {
                    title: format!(
                        "Item {i} — deliberately long label for testing the menu width cap"
                    )
                    .into(),
                    search_text: None,
                    icon: None,
                    checked: Some(i == self.probe.selection.get().unwrap_or(17)),
                    disabled: i == 1,
                    divider: i == 2,
                    danger: false,
                })
                .collect(),
            select: Rc::new(move |index, _, cx| {
                select
                    .update(cx, |view, _| view.probe.selection.set(Some(index)))
                    .unwrap();
            }),
        };
        let filters = [["近 7 天", "近 30 天"], ["全部", "听写后处理"]];
        let groups = filters.into_iter().enumerate().map(|(index, labels)| {
            let group = p.segments(("filters", index));
            let probe = self.probe.clone();
            group
                .track()
                .children(labels.into_iter().enumerate().map(|(i, text)| {
                    group
                        .item(
                            ("filter", index * 2 + i),
                            text,
                            self.probe.filters[index].get() == i,
                        )
                        .on_press(cx.listener(move |view, _, _, cx| {
                            view.probe.filters[index].set(i);
                            cx.notify();
                        }))
                }))
                .on_children_prepainted(move |bounds, _, _| {
                    let [.., first, second] = bounds.as_slice() else {
                        panic!("missing filter choices")
                    };
                    probe.segments[index].set([*first, *second]);
                })
        });
        let trigger = self.probe.clone();
        let menu_probe = self.probe.clone();
        div()
            .relative()
            .size_full()
            .bg(p.bg)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|_, event: &KeyDownEvent, w, cx| {
                if !popconfirm_focused(w, cx) {
                    menu_key(&event.keystroke.key, w, cx);
                }
            }))
            .child(
                col()
                    .absolute()
                    .left(px(270.))
                    .top(px(16.))
                    .gap(px(8.))
                    .children(groups),
            )
            .child(
                OverlayScroll::new("test-scroll", p, rows)
                    .track_scroll(&self.probe.scroll)
                    .absolute()
                    .top(px(16.))
                    .left(px(16.))
                    .w(px(224.))
                    .h(px(160.)),
            )
            .child(
                OverlayScroll::new("test-short", p, natural)
                    .track_scroll(&self.probe.natural)
                    .fit_content()
                    .absolute()
                    .top(px(200.))
                    .left(px(16.))
                    .w(px(224.))
                    .max_h(px(72.)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .on_children_prepainted(move |bounds, _, _| trigger.trigger.set(bounds[0]))
                    .child(bubble),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(16.))
                    .right(px(16.))
                    .w(px(128.))
                    .on_children_prepainted(move |bounds, _, _| menu_probe.menu.set(bounds[0]))
                    .child(menu),
            )
            .child(
                col()
                    .absolute()
                    .left(px(270.))
                    .top(px(120.))
                    .w(px(200.))
                    .child(OdometerNumber::new(
                        "stat",
                        p,
                        if expanded { "1.2K" } else { "980" },
                        24.,
                        p.ink,
                    ))
                    .child(OdometerNumber::new(
                        "rate",
                        p,
                        if expanded { "90%" } else { "89%" },
                        16.,
                        p.ink,
                    ))
                    .child(OdometerNumber::live(p, "0:31", "9:59", 12., p.text))
                    .child(
                        SemanticText::path("/home/桌面/folder/👩‍💻/transcript.txt").label(
                            p,
                            13.,
                            FontWeight::MEDIUM,
                            p.text,
                        ),
                    )
                    .child(StreamingText::new(
                        "stream",
                        if expanded {
                            "你好 👋\nSecond line"
                        } else {
                            "你"
                        },
                        14.,
                        p.text,
                    ))
                    .child(ListDeleteCollapse::new(
                        "row",
                        expanded,
                        div().h(px(32.)).child("Row"),
                        |_, _| {},
                    )),
            )
    }
}

fn mouse(w: &mut Window, cx: &mut App, position: Point<Pixels>, down: bool) {
    let event = if down {
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        })
    } else {
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        })
    };
    w.dispatch_event(event, cx);
    w.draw(cx).clear();
}

fn click(w: &mut Window, cx: &mut App, position: Point<Pixels>) {
    mouse(w, cx, position, true);
    mouse(w, cx, position, false);
}

fn press(w: &mut Window, cx: &mut App, key: &str) {
    w.dispatch_event(
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
        }),
        cx,
    );
    w.draw(cx).clear();
}

fn exercise_gallery(desktop: Arc<Desktop>, cx: &mut App) {
    let workspace = cx.new(|cx| Workspace::new(desktop, Default::default(), cx));
    workspace.update(cx, |s, _| {
        s.size = size(760., 520.);
        s.lang = crate::locale::Language::new("en");
        assert!(!s.gallery.is_open());
    });
    let window: AnyWindowHandle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(760.), px(520.)),
                ))),
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                w.set_rem_size(px(16.));
                let ws = workspace.clone();
                cx.new(|cx| gpui_component::Root::new(ws, w, cx))
            },
        )
        .expect("open hidden gallery fixture")
        .into();
    window
        .update(cx, |_, w, cx| {
            w.focus(&workspace.read(cx).focus);
            w.draw(cx).clear();
            let shortcut = if cfg!(target_os = "macos") {
                "cmd-shift-g"
            } else {
                "ctrl-shift-g"
            };
            press(w, cx, shortcut);
            assert!(
                workspace.read(cx).gallery.is_open(),
                "gallery shortcut did not open the sheet"
            );
            for tab in 0..4 {
                workspace.update(cx, |s, cx| {
                    s.gallery.tab = tab;
                    cx.notify();
                });
                w.draw(cx).clear();
            }
            // At minimum width the first tab must be clickable below the title.
            click(w, cx, point(px(90.), px(108.)));
            assert!(
                workspace.read(cx).gallery.is_open(),
                "tab click dismissed the sheet"
            );
            assert_eq!(workspace.read(cx).gallery.tab, 0, "Tokens tab is obscured");
            press(w, cx, "escape");
            assert!(
                !workspace.read(cx).gallery.is_open(),
                "escape should close gallery"
            );
            workspace.update(cx, |s, cx| {
                s.dialog(
                    crate::ui::DialogSpec::new("Behind gallery", "Keep this open", "OK")
                        .fields(vec![crate::ui::Field::new("Name", "original")]),
                    w,
                    cx,
                    |_, _, _, _| panic!("Enter reached a covered dialog"),
                );
            });
            w.draw(cx).clear();
            let prior = w.focused(cx).expect("dialog input has focus");
            press(w, cx, shortcut);
            assert!(workspace.read(cx).gallery.is_open());
            assert!(!prior.is_focused(w), "covered input still has focus");
            press(w, cx, "enter");
            press(w, cx, "escape");
            assert!(!workspace.read(cx).gallery.is_open());
            assert!(prior.is_focused(w), "focus must return to the covered input");
            assert!(workspace.read(cx).has_dialog());
            press(w, cx, "escape");
            assert!(!workspace.read(cx).has_dialog());
            println!("PASS modal stack: Enter isolated and Escape closes one layer at a time");
            w.remove_window();
        })
        .expect("exercise component gallery");
    println!("PASS component gallery: opens, renders all 4 tabs, closes on Escape");
}

fn exercise_vocabulary_no_switches(desktop: Arc<Desktop>, cx: &mut App) {
    let entry = desktop
        .core
        .add_vocabulary("OpenLessTestWord".into(), None)
        .expect("seed vocab word");
    let workspace = cx.new(|cx| Workspace::new(desktop.clone(), Default::default(), cx));
    let grid = workspace.update(cx, |s, cx| {
        s.size = size(1000., 700.);
        s.lang = crate::locale::Language::new("en");
        s.page = crate::shell::Page::Vocab;
        s.load_vocabulary_sync_for_selftest(cx)
    });
    let window: AnyWindowHandle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(1000.), px(700.)),
                ))),
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                w.set_rem_size(px(16.));
                let ws = workspace.clone();
                cx.new(|cx| gpui_component::Root::new(ws, w, cx))
            },
        )
        .expect("open hidden vocab fixture")
        .into();
    window
        .update(cx, |_, w, cx| {
            w.focus(&workspace.read(cx).focus);
            w.draw(cx).clear();
            let card = {
                let layout = grid.0.borrow();
                // With a single seeded word the content is exactly one row.
                let row = layout
                    .last_item_size
                    .expect("vocabulary grid rendered")
                    .contents;
                let bounds = layout.base_handle.bounds();
                // Hit the term label, away from the edit and delete controls.
                bounds.origin + point(row.height, row.height / 2.)
            };
            assert!(!workspace.read(cx).has_dialog());
            click(w, cx, card);
            assert!(
                workspace.read(cx).has_dialog(),
                "no editor after clicking the term at {card:?}"
            );
            assert_eq!(workspace.read(cx).form_text(0, cx), entry.phrase);
            press(w, cx, "escape");
            assert!(
                !workspace.read(cx).has_dialog(),
                "escape must dismiss the editor"
            );
            w.remove_window();
        })
        .expect("exercise vocabulary click");
    let words = desktop.core.vocabulary_snapshot().unwrap().words;
    let saved = words
        .iter()
        .find(|word| word.id == entry.id)
        .expect("word retained");
    assert_eq!(saved.phrase, entry.phrase);
    assert!(saved.enabled);
    desktop
        .core
        .remove_vocabulary_entries(&std::collections::HashSet::from([entry.id]))
        .expect("remove fixture word");
    println!("PASS vocabulary: clicked term, checked editor, cancelled and reread unchanged word");
}

pub(crate) fn exercise(desktop: Arc<Desktop>, cx: &mut App) {
    exercise_gallery(desktop.clone(), cx);
    exercise_vocabulary_no_switches(desktop.clone(), cx);
    exercise_pack_grid(desktop.clone(), cx);
    exercise_routing_split(desktop.clone(), cx);
    let workspace = cx.new(|cx| Workspace::new(desktop, Default::default(), cx));
    let probe = Rc::new(Probe::default());
    let focus = cx.focus_handle();
    let window: AnyWindowHandle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(640.), px(440.)),
                ))),
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                w.focus(&focus);
                let view = cx.new(|_| Fixture {
                    probe: probe.clone(),
                    focus: focus.clone(),
                });
                cx.new(|cx| gpui_component::Root::new(view, w, cx))
            },
        )
        .expect("create hidden design-system window")
        .into();
    window
        .update(cx, |_, w, cx| {
            w.draw(cx).clear();
            for (group, index, expected) in [(0, 1, [1, 0]), (1, 1, [1, 1]), (0, 0, [0, 1])] {
                let buttons = probe.segments[group].get();
                assert_eq!(buttons[0].top(), buttons[1].top());
                assert!(buttons[0].right() < buttons[1].left());
                assert!(buttons[0].size.width > px(0.) && buttons[1].size.width > px(0.));
                click(w, cx, buttons[index].center());
                assert_eq!(probe.filters.each_ref().map(Cell::get), expected);
            }
            println!("PASS horizontal selectors: 3 clicks, independent period and purpose, disjoint bounds");
            let viewport = probe.scroll.bounds();
            assert_eq!(viewport.size, size(px(224.), px(160.)));
            assert_eq!(
                probe.scroll.bounds_for_item(0).unwrap().size.width,
                viewport.size.width
            );
            assert_eq!(probe.scroll.max_offset().height, px(640.));
            assert_eq!(probe.natural.bounds().size.height, px(48.));
            let drag = |w: &mut Window, cx: &mut App| {
                let start = point(viewport.right() - px(3.), viewport.top() + px(12.));
                let end = point(viewport.right() + px(30.), viewport.bottom() + px(30.));
                mouse(w, cx, start, true);
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: end,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    }),
                    cx,
                );
                mouse(w, cx, end, false);
            };
            drag(w, cx);
            assert_eq!(
                probe.scroll.offset().y,
                px(-640.),
                "drag past the bottom clamps"
            );
            probe.scroll.set_offset(Point::default());
            probe.expanded.set(true);
            w.draw(cx).clear();
            assert_eq!(probe.scroll.bounds(), viewport);
            assert_eq!(probe.natural.bounds().size.height, px(72.));
            assert_eq!(probe.natural.max_offset().height, px(148.));
            drag(w, cx);
            assert_eq!(
                probe.scroll.offset().y,
                px(0.),
                "hidden thumb has no hit target"
            );
            w.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: viewport.center(),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-36.))),
                    ..Default::default()
                }),
                cx,
            );
            w.draw(cx).clear();
            assert_eq!(
                probe.scroll.offset().y,
                px(-36.),
                "hidden bars still allow scrolling"
            );

            let button = probe.trigger.get().center();
            click(w, cx, button);
            assert!(popconfirm_focused(w, cx));
            press(w, cx, "escape");
            assert!(focus.is_focused(w));
            click(w, cx, button);
            click(w, cx, point(px(4.), px(4.)));
            assert!(!popconfirm_focused(w, cx));
            assert_eq!(probe.deletes.get(), 0);
            click(w, cx, button);
            assert!(
                popconfirm_focused(w, cx),
                "confirmation reopens after outside click"
            );
            press(w, cx, "tab");
            assert!(
                popconfirm_focused(w, cx),
                "Tab stays inside the confirmation"
            );
            press(w, cx, "enter");
            assert_eq!(probe.deletes.get(), 1);
            assert!(focus.is_focused(w));

            let picker = probe.menu.get();
            click(w, cx, picker.center());
            w.draw(cx).clear();
            Menu::assert_dropdown_alignment(w, cx);
            // The last checked option must already be visible above a trigger
            // near the bottom of the window, before any user scroll.
            click(
                w,
                cx,
                point(picker.right() - px(30.), picker.top() - px(22.)),
            );
            assert_eq!(
                probe.selection.get(),
                Some(17),
                "open upward at selected row"
            );

            click(w, cx, picker.center());
            assert!(menu_key("down", w, cx), "picker did not open");
            workspace.update(cx, |s, cx| s.open_gallery(w, cx));
            assert!(!menu_key("enter", w, cx), "covered picker consumed Enter");
            assert!(!menu_key("escape", w, cx), "picker swallowed gallery Escape");
            workspace.update(cx, |s, cx| s.close_gallery(w, cx));
            assert!(focus.is_focused(w), "focus returned to the closed picker");
            assert_eq!(probe.selection.get(), Some(17));

            // A background completion can present a dialog while the picker owns focus.
            click(w, cx, picker.center());
            assert!(menu_key("down", w, cx));
            assert!(!focus.is_focused(w));
            workspace.update(cx, |s, cx| {
                s.dialog(
                    crate::ui::DialogSpec::new("Completed", "Review result", "OK"),
                    w,
                    cx,
                    |_, _, _, _| panic!("Escape submitted the dialog"),
                );
                assert!(s.has_dialog());
                s.key(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("escape").unwrap(),
                        is_held: false,
                    },
                    w,
                    cx,
                );
                assert!(!s.has_dialog(), "the picker swallowed the first Escape");
            });
            assert!(focus.is_focused(w), "dialog restored a hidden search field");
            assert_eq!(probe.selection.get(), Some(17));

            probe.selection.set(Some(0));
            w.draw(cx).clear();
            click(w, cx, picker.center());
            press(w, cx, "down");
            press(w, cx, "enter");
        })
        .expect("exercise shared controls");
    assert_eq!(
        probe.selection.get(),
        Some(2),
        "skip a disabled row and apply the selection after releasing the parent view"
    );
    window.update(cx, |_, w, _| w.remove_window()).unwrap();
    println!(
        "PASS shared GPUI controls: overlay width, drag, hidden mode, wheel, intrinsic height, confirmation and menu input"
    );
}
