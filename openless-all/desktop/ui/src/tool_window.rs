use gpui::{prelude::*, *};
use gpui_component::Root;

pub(crate) struct ToolWindow<T: Render> {
    pub handle: WindowHandle<Root>,
    _marker: std::marker::PhantomData<T>,
}

impl<T: Render> ToolWindow<T> {
    pub fn open(
        title: SharedString,
        initial: [f32; 2],
        minimum: [f32; 2],
        cx: &mut App,
        create: impl FnOnce(&mut Window, &mut Context<T>) -> T + 'static,
        close: fn(&mut T, &mut Window, &mut Context<T>) -> bool,
    ) -> anyhow::Result<Self> {
        let area = crate::capsule::platform::targets(
            openless_core::CapsuleDisplayMode::ForegroundWindowScreen,
            cx,
        )
        .into_iter()
        .next();
        let display_id = area.as_ref().map(|display| display.id());
        let mut dimensions = size(px(initial[0]), px(initial[1]));
        if let Some(display) = area {
            let area = crate::capsule::platform::work_area(display.as_ref()).size;
            dimensions.width = dimensions.width.min((area.width - px(32.)).max(px(300.)));
            dimensions.height = dimensions.height.min((area.height - px(64.)).max(px(240.)));
        }
        let options = WindowOptions {
            kind: WindowKind::Floating,
            show: !cfg!(windows),
            focus: !cfg!(any(windows, target_os = "linux")),
            #[cfg(target_os = "linux")]
            window_decorations: Some(WindowDecorations::Server),
            #[cfg(target_os = "linux")]
            titlebar: Some(TitlebarOptions {
                title: Some(title.clone()),
                ..Default::default()
            }),
            #[cfg(not(target_os = "linux"))]
            titlebar: Some(TitlebarOptions {
                title: Some(title.clone()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                display_id, dimensions, cx,
            ))),
            window_min_size: Some(size(
                dimensions.width.min(px(minimum[0])),
                dimensions.height.min(px(minimum[1])),
            )),
            display_id,
            app_id: Some(crate::WINDOW_APP_ID.into()),
            ..Default::default()
        };
        let handle = cx.open_window(options, |w, cx| {
            #[cfg(target_os = "linux")]
            w.set_window_title(&title);
            crate::access::attach(w, cx);
            let view = cx.new(|cx| {
                cx.observe_window_activation(w, |_, w, cx| crate::access::activation(w, cx))
                    .detach();
                create(w, cx)
            });
            let owner = view.downgrade();
            w.on_window_should_close(cx, move |w, cx| {
                owner.update(cx, |s, cx| close(s, w, cx)).unwrap_or(true)
            });
            cx.new(|cx| Root::new(view, w, cx))
        })?;
        #[cfg(windows)]
        handle.update(cx, |_, w, _| w.activate_window())?;
        Ok(Self {
            handle,
            _marker: std::marker::PhantomData,
        })
    }

    pub fn dismiss(self, cx: &mut App) {
        let _ = self.handle.update(cx, |_, w, _| w.remove_window());
    }
}
