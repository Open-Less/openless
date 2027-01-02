# GPUI for OpenLess

This is the desktop source of the Apache-2.0 `gpui` 0.2.2 crate. The SHA-256 of the crates.io archive is `979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707`.
The root workspace uses one path override for every desktop target. The manifest excludes examples and development dependencies. Native renderer sources, build scripts, shaders and the license are included.

## Local changes
- Unfocused macOS popups without a titlebar use a borderless nonactivating panel, clear background and no window shadow. They decline key and main status. The existing display link updates mouse pass-through against the window-local input regions.
- AppKit uses the registration domain for its autofill default. No preference is written during application launch.
- An optional AppKit delegate callback defers termination while a multiwindow owner handles unsaved edits and drains work. Reopen returns the delegate's native BOOL result.
- Imported from the audited tree at `8bc4fc47` (tree SHA-256 `a64e53acddf7750f119a70e08ddb4edc4b5579b01663dcb8f85e9063b840fd51`). Window input dispatch and its result are crate-private. The old benchmark export is unnecessary for the desktop kit.

- macOS keeps the original key-down event through `doCommandBySelector:` so text services preserve the native autorepeat flag. Shortcut interpretation remains with the receiving window.

- The launcher can call `App::stop_event_loop` on startup failure to run shutdown hooks and return its own exit status. macOS posts an application event after `stop:` to wake AppKit. Linux honors a stop during startup before entering calloop.

- `window/layers.rs`, `window.rs` and `scene.rs` expose an axis-aligned paint transform and a one-frame range in the existing display list. Replay uses the original geometry and never re-registers event handlers. The range expires on the next frame, a resize, a scale change or an atlas eviction. Input regions and accessibility bounds use the same transform as painting.
- The Metal, Direct3D and Blade renderers use the same normalized Gaussian weights for modal backdrops. A scene barrier separates foreground controls from the two filter passes. The GPU reuses the path texture between path batches. Windows copies from its swap chain. Metal and Blade allocate a source only while a filter is active.
- macOS detaches the frame callback and display link before deferred native window closure. A next-frame callback that removes its window ends the draw cycle immediately.
- macOS respects `LSUIElement` in `Info.plist` during launch so menu-bar mode avoids Dock activation until a regular window opens, and forwards reopen requests whenever no main window is active.
- X11 drains buffered window events once after a window opens. A synchronous XCB reply can queue `MapNotify` without leaving the socket readable, stalling the first frame until unrelated input arrives.
- X11 supplies raw handles and applies override-redirect and an empty input shape before mapping the popup. Wayland requires layer-shell for nonfocused popups, since an xdg-shell toplevel can take keyboard focus. Other windows use xdg-shell. The target monitor and input region follow the renderer.
- Background applications can disable automatic quit on the last Linux window. Both X11 and Wayland default to automatic quit.
- Both Linux backends implement `Window::set_input_regions`. Empty regions pass all pointer events through the panel. The existing XDG portal connection tracks the desktop animation preference when available.
- Grid fractions in `taffy.rs` have explicit precision for the current Rust compiler.
- `elements/text.rs` keeps measured `TextRun` slices immutable across Taffy re-measurement passes and keys cached layout on `truncate_width`, fixing a UTF-8 char-boundary panic when truncated CJK text is re-measured wider.
- `Cargo.toml` and `build.rs` restrict `blade-*`/`naga` to Linux/FreeBSD targets and disable unused `image` codecs (`rav1e`/`exr`/`qoi`), eliminating unused shader/codec dependencies on macOS and Windows.
- `platform/mac/metal_renderer.rs` retains the Metal backdrop texture across rapid modal toggles before releasing after sustained non-blur idle.
- `window.rs` exposes `Window::mark_view_dirty_now` so parent views can invalidate a specific cached child `AnyView` in the current frame without disturbing sibling caches or child `GlobalElementId`s.
- `elements/uniform_list.rs` avoids redundant `measure_item` passes in `request_layout`/`prepaint` and exposes `UniformList::with_item_height` so fixed-height virtual lists skip throwaway row-0 rendering.
- `platform/{mac/shaders.metal,blade/shaders.wgsl,windows/shaders.hlsl}` render rounded quads, shadows, and sprites with CSS `corner-shape: superellipse(1.25)` (`n = 2^1.25`) continuous corners while keeping pills and circles (`corner_radius >= min(w, h)/2 - 0.5`) geometrically round.

When updating GPUI, retain the upstream license and repeat the native window checks on macOS, Windows, X11 and Wayland. Exercise interrupted transitions, resized windows and the capsule input regions.
