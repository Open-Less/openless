use std::{
    os::fd::AsRawFd,
    time::{Duration, Instant},
};
use wayland_client::{protocol::wl_registry, Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1 as token, xdg_activation_v1 as activation,
};
#[derive(Default)]
struct State {
    global: Option<u32>,
    token: Option<String>,
}
fn valid(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && !value.chars().any(char::is_control)
}
pub fn launch_token() -> Option<String> {
    if let Some(token) = crate::portal_context::activation() {
        return Some(token);
    }
    std::env::var_os("WAYLAND_DISPLAY")?;
    let connection = Connection::connect_to_env().ok()?;
    let mut queue = connection.new_event_queue::<State>();
    let qh = queue.handle();
    let registry = connection.display().get_registry(&qh, ());
    let mut state = State::default();
    let deadline = Instant::now() + Duration::from_millis(150);
    while state.global.is_none() {
        pump(&connection, &mut queue, &mut state, deadline)?;
    }
    let activation: activation::XdgActivationV1 = registry.bind(state.global?, 1, &qh, ());
    let token = activation.get_activation_token(&qh, ());
    token.set_app_id("top.openless.OpenLess".into());
    token.commit();
    while state.token.is_none() {
        pump(&connection, &mut queue, &mut state, deadline)?;
    }
    token.destroy();
    activation.destroy();
    state.token.filter(|token| valid(token))
}
fn pump(
    connection: &Connection,
    queue: &mut wayland_client::EventQueue<State>,
    state: &mut State,
    deadline: Instant,
) -> Option<()> {
    queue.dispatch_pending(state).ok()?;
    connection.flush().ok()?;
    if state.token.is_some() {
        return Some(());
    }
    if Instant::now() >= deadline {
        return None;
    }
    if let Some(reader) = queue.prepare_read() {
        let mut fd = libc::pollfd {
            fd: reader.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe {
            libc::poll(
                &mut fd,
                1,
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(150) as i32,
            )
        } <= 0
        {
            return None;
        }
        reader.read().ok()?;
    }
    queue.dispatch_pending(state).ok()?;
    Some(())
}
impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            if interface == "xdg_activation_v1" {
                state.global = Some(name);
            }
        }
    }
}
wayland_client::delegate_noop!(State:ignore activation::XdgActivationV1);
impl Dispatch<token::XdgActivationTokenV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &token::XdgActivationTokenV1,
        event: token::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let token::Event::Done { token } = event {
            if valid(&token) {
                state.token = Some(token);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn untrusted_or_empty_activation_tokens_cannot_enter_launch_environment() {
        assert!(!valid(""));
        assert!(!valid("a\n"));
        assert!(!valid(&"x".repeat(4097)));
        assert!(valid("opaque-activation-token"));
    }
}
