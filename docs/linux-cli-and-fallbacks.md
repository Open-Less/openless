# Linux CLI Mode, Multi-API Fallbacks & Dual Frontends

## 1. Multi-API Fallback Chains

OpenLess on Linux no longer depends on a single input method or compositor protocol at runtime.

### Text Insertion (`LinuxTextInserter`)
1. **Fcitx5 focused ticket** (`CaptureFocusedDictationTarget` -> `CommitDictationTarget`) — zero clipboard interference, full Unicode, password-field safe.
2. **AT-SPI2 `EditableText`** (opt-in via Permissions -> Accessibility text targets) — verified editable text controls with stale-content rejection and full-field voice edit support.
3. **Session Clipboard Fallback** (`wl-copy` on Wayland -> `xclip` / `xsel` on X11/XWayland -> running Fcitx5) — returns `CopiedFallback` instead of dropping dictated text in terminals, GNOME/IBus, or non-AT-SPI apps.
4. **Terminal Direct Output** (`openless ctl dictate`) — prints recognized text straight to `stdout` for Zsh/Bash/Fish/tmux/Neovim cursor insertion.

### Global Hotkeys
1. **XDG GlobalShortcuts Portal** (Wayland/KDE/GNOME/wlroots, explicitly authorized; uses Freedesktop Shortcuts Spec XKB keysym triggers).
2. **Pure X11 `XGrabKey`** (automatically enabled on pure X11 sessions when Fcitx5 is unavailable; runtime `dlopen("libX11.so.6")` with zero compile-time X11 dependency).
3. **Fcitx5 Plugin** (within connected Fcitx5 input contexts).
4. **CLI / Unix Control Socket** (`openless ctl toggle|dictate|ask`) — works in any window manager (Sway, Hyprland, i3, KDE, GNOME) and over TTY/SSH.

### Active Window Identity, Selection, Picker & Audio Fallbacks
- **Front App Detection (`active_window.rs`)**: `Fcitx5` -> `AT-SPI2` -> `Hyprland (hyprctl)` -> `Sway (swaymsg)` -> `X11 (_NET_ACTIVE_WINDOW / _NET_WM_PID / WM_CLASS via dlopen libX11)` — metadata only, never reads window titles; feeds automatic per-app style routing even without Fcitx5/AT-SPI.
- **Selection Capture & Replacement (`selection.rs`, `qa.rs`, `text_access.rs`)**: `Fcitx5` -> `AT-SPI2 Text::GetSelection / DeleteText+InsertText` (direct replace + revert) -> `PRIMARY selection (wl-paste --primary / xclip / xsel)` with sensitive-app blocking and clipboard fallback (`CopiedFallback`).
- **File & Directory Picker (`portal_picker.rs`, `system.rs`)**: `org.freedesktop.portal.FileChooser` D-Bus Portal first (native KDE/GNOME/wlroots dialogs) -> `kdialog` -> `zenity`.
- **Microphone Default Detection (`capabilities.rs`)**: `pactl` -> `wpctl inspect @DEFAULT_AUDIO_SOURCE@` (for minimal PipeWire systems without `pulseaudio-utils`).

---

## 2. Dual GUI Frontends (Qt6 & GTK4)

```sh
openless                  # Default: Qt6 WebEngine (auto-falls back to GTK if Qt binary is absent)
openless --frontend=qt    # Explicit Qt6 WebEngine
openless --frontend=gtk   # Explicit GTK4 + WebKitGTK
openless --frontend=auto  # Automatic Qt -> GTK selection
```

Both shells share one singleton lock (`openless.lock`), one window handoff socket (`openless-host.sock`), one Rust backend (`openless-linux-web`), SSE auto-reconnect, render-process crash recovery, orphan-backend cleanup, and non-layer-shell fallback windows on GNOME Wayland and X11.

---

## 3. Headless & Command-Line Mode (`openless --headless` / `openless ctl`)

### Start & Manage Headless Daemon
```sh
openless --headless             # Run in foreground (for systemd or scripts)
openless ctl daemon start       # Start detached in background and wait until ready
openless ctl status             # Human-readable status (keyring, style, mic, adapters)
openless ctl status --json      # Machine-readable JSON status
openless ctl daemon stop        # Stop cleanly (alias: openless ctl quit)
```

### Dictation & Terminal Q&A
```sh
openless ctl dictate                      # Press Enter/Space to finish, Esc/Ctrl+C to cancel; prints text to stdout
openless ctl dictate --copy               # Also copy result to system clipboard
openless ctl dictate --raw                # Raw ASR output without polish
openless ctl dictate --translate          # Dictate with translation enabled
openless ctl dictate --note               # Save directly as a quick note
openless ctl dictate --json --auto-start  # Auto-start daemon & output JSON
openless ctl toggle                       # Toggle recording (ideal for WM/DE shortcuts)
openless ctl ask "解释一下 systemd user"    # Stream answer directly to stdout
openless ctl ask                          # Voice Q&A in terminal, stream answer to stdout
```

### Headless Management (No GUI Required)
```sh
openless ctl styles              # List output style packs (* = active)
openless ctl style <pack-id>     # Switch active style pack
openless ctl mics                # List microphones (* = selected, d = default)
openless ctl mic "<device>"      # Select microphone (`default` resets to system default)
openless ctl history --limit 10  # Print recent dictation history
```

### Terminal Shortcut & Systemd Integration
```sh
# Zsh (default Alt+V; override with --key '^G')
eval "$(openless ctl init zsh)"

# Bash (default Alt+V)
eval "$(openless ctl init bash)"

# Fish (default Alt+V)
openless ctl init fish | source

# tmux (default Prefix + v)
openless ctl init tmux >> ~/.tmux.conf

# Neovim (default Alt+V)
openless ctl init nvim > ~/.config/nvim/plugin/openless.lua

# systemd --user service for headless auto-start
mkdir -p ~/.config/systemd/user
openless ctl init systemd > ~/.config/systemd/user/openless-headless.service
systemctl --user enable --now openless-headless.service
```
