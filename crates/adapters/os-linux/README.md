# Linux desktop integration

The session bus must expose the OpenLess Fcitx5 add-on at `org.fcitx.Fcitx5`, object
`/openless`, interface `org.fcitx.Fcitx.OpenLess1`. The host probes its read-only
foreground method. Fresh installations can build the matching module from
[fcitx5](fcitx5) with CMake, a C++17 compiler and the Fcitx5Core and Fcitx5ModuleDBus
development packages. Configure the install prefix and GNUInstallDirs libdir to
match the distribution's Fcitx5 layout, then restart Fcitx5 after installation.
Do not install two providers of the same D-Bus object. Without the module, document
access reports restricted. An editor must expose surrounding text with a verifiable
cursor. The module accepts the current owner of the session bus name
`com.openless.app.Input`, binds receipts to that unique sender and drops them on
owner changes, focus loss, destruction or capability changes. The session bus
isolates user sessions. It does not verify executable signatures. A dispatched commit
without a matching read-back returns an unknown outcome, so the host must avoid retries.

Global raw hotkeys require X11 with XInput 2. Wayland reports restricted, since XWayland
cannot observe keys in other Wayland clients. Dispatch Wayland window requests through
the surface owner in the UI event loop. Keep overlays noninteractive until explicit focus.
Clipboard copy needs `wl-copy` on Wayland or `xclip` on X11. Desktop integration uses
`xdg-open`, FileManager1, StatusNotifierWatcher, Notifications and Secret Service.
The settings shortcut uses GNOME Control Center where available.

Native acceptance remains pending. Use an isolated desktop session with a synthetic
profile. Confirm XDG default and override paths, icon and autostart discovery, a sandbox
keyring round trip, and tray events. Verify X11 modifier sides and ESC during recording.
For each display server, serialize focus tests in one temporary editable field, confirm
the overlay leaves focus alone and stop immediately on target loss.
