use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

thread_local! {
    pub(super) static X: Option<(RustConnection,usize)>=x11rb::connect(None).ok();
}

pub(super) fn install_icon(w: &Window, cx: &App) {
    if cx.compositor_name() != "X11" {
        return;
    }
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    let RawWindowHandle::Xcb(native) = handle.as_raw() else {
        return;
    };
    X.with(|x| {
        let (conn, _) = x.as_ref()?;
        let atom = conn
            .intern_atom(false, b"_NET_WM_ICON")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let image =
            image::load_from_memory(include_bytes!("../../../../shared/assets/desktop/64x64.png"))
                .ok()?
                .into_rgba8();
        let mut data = vec![image.width(), image.height()];
        data.extend(image.pixels().map(|p| {
            let [r, g, b, a] = p.0;
            u32::from_be_bytes([a, r, g, b])
        }));
        conn.change_property32(
            PropMode::REPLACE,
            native.window.get(),
            atom,
            AtomEnum::CARDINAL,
            &data,
        )
        .ok()?;
        conn.flush().ok()
    });
}
