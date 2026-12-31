# khoai-bar Specification

## 1. Overview
`khoai-bar` is a lightweight, personal floating "islands" taskbar written in Rust for Ubuntu running on X11 (GNOME/Mutter). Inspired by Smooth, it groups desktop controls, clock, media, and system telemetry into rounded translucent pill islands anchored along the bottom edge of the screen.

Primary design goals:
- Low memory and CPU overhead (single lightweight native process).
- Clean modular architecture separating X11 platform logic, background data collectors, configuration, and UI rendering.
- Live customization via an integrated Settings Panel backed by hot-reloaded TOML configuration.
- Designed strictly for X11 so it coexists cleanly with `khoai-fish` and standard desktop windows.

## 2. Scope & Roadmap

### v0.1 (Foundation)
- Full-width transparent bottom dock window on X11 with rounded floating pill islands.
- X11 integration: dock hints, dynamic bottom struts, XRandR primary monitor detection, and Shape extension click-through for empty gaps.
- Hot-reloaded `~/.config/khoai-bar/config.toml` and `--reset-ui` CLI recovery flag.
- Background `sysinfo` collector (CPU, RAM) and live clock/date island.
- Basic interactive Settings Panel (Appearance, Layout, Behavior, Presets).
- Smart Auto-hide (`always`, `autohide`, `smart` modes).

### v0.2 (Media, System & Personal Ecosystem)
- D-Bus collectors via `zbus`:
  - `MPRIS` media pill (track title, play/pause/next/prev).
  - `UPower` battery status and percentage.
  - Volume/network indicators.
- Dashboard popup triggered by clicking the center island (calendar, quick notes, optional study/focus timer).
- Ecosystem integrations:
  - Toggle button to show/hide `khoai-fish`.
  - Optional mini Docker/port status indicator for local development services.

## 3. Tech Stack
- **Language:** Rust (2021 edition)
- **UI Framework:** `eframe` / `egui`
- **X11 Integration:** `x11rb` (core protocol, XRandR, Shape extension)
- **Telemetry:** `sysinfo` (CPU, RAM)
- **Time:** `chrono`
- **Config & Persistence:** `serde`, `toml` (with lightweight mtime polling for hot-reload)

## 4. Architecture & Module Layout

```text
khoai-bar/
├── Cargo.toml
├── docs/
│   └── SPEC.md
└── src/
    ├── main.rs                 # CLI flags (--reset-ui), app bootstrap, event loop
    ├── config.rs               # Config schema, defaults, load/save, hot-reload watcher
    ├── platform/
    │   ├── mod.rs
    │   └── x11.rs              # XRandR geometry, dock hints, struts, Shape click-through, window state check
    ├── collectors/
    │   ├── mod.rs
    │   └── system.rs           # Background thread polling CPU/RAM every 1s via channel
    └── ui/
        ├── mod.rs
        ├── bar.rs              # Main islands rendering, hover feedback, hide/show slide animation
        └── settings.rs         # Floating Settings Panel (tabs, live preview, save/reset)

```

## 5. Configuration Schema (`~/.config/khoai-bar/config.toml`)

```toml
[appearance]
bg_color = "#181825"
bg_alpha = 0.72
text_color = "#cdd6f4"
accent_color = "#b4befe"
border_width = 1.0
border_alpha = 0.14
corner_radius = 16.0
bar_height = 44.0
bottom_margin = 8.0
island_gap = 12.0

[behavior]
hide_mode = "smart"         # "always" | "autohide" | "smart"
hide_delay_ms = 200
trigger_height_px = 4
monitor = "primary"         # "primary" or XRandR output name

[layout]
left = ["launcher"]
center = ["clock"]
right = ["system_stats"]

[modules.launcher]
enabled = true
label = "khoai-bar"

[modules.clock]
enabled = true
format = "%a %d %b  %H:%M"

[modules.system_stats]
enabled = true
show_cpu = true
show_ram = true
refresh_interval_ms = 1000

```

### Recovery & Safety

* If `config.toml` does not exist on startup, generate it with safe defaults.
* If `config.toml` fails to parse, log a concise warning to stderr and fall back to defaults without crashing.
* Running `khoai-bar --reset-ui` overwrites `appearance` and `behavior` with safe visible defaults (`bg_alpha = 0.72`, `hide_mode = "always"` or `"smart"`, valid dimensions).

## 6. X11 Platform Specification

1. **Monitor Detection:**
* Query XRandR to locate the target monitor geometry `(x, y, width, height)`.
* Default to the primary monitor; never assume origin is `(0, 0)` in multi-monitor setups.


2. **Window Hints:**
* Set `_NET_WM_WINDOW_TYPE` to `_NET_WM_WINDOW_TYPE_DOCK`.
* Set `_NET_WM_STATE` to include `_NET_WM_STATE_SKIP_TASKBAR` and `_NET_WM_STATE_SKIP_PAGER`.
* Keep window frameless, transparent (`clear_color = [0.0, 0.0, 0.0, 0.0]`), and always on top.


3. **Dynamic Struts (`_NET_WM_STRUT_PARTIAL`):**
* `hide_mode == "always"`: Reserve `bar_height + bottom_margin` pixels along the bottom edge of the target monitor so maximized windows do not overlap the bar.
* `hide_mode == "autohide"` or `"smart"`: Set bottom strut to `0` so maximized/fullscreen windows can use 100% of the screen height.


4. **Click-Through (X11 Shape Extension):**
* Compute bounding rectangles for every rendered island during each layout pass.
* Apply Shape `Input` rectangles to the X11 window whenever island positions/sizes change so clicks on empty transparent gaps pass directly to windows underneath.
* When hidden, keep only a thin bottom trigger strip (`trigger_height_px`) active for pointer detection.


5. **Smart Auto-hide Detection:**
* Poll active/top-level X11 windows periodically (lightweight check) to detect if any window on the target monitor is maximized vertically/both or fullscreen.
* Slide bar down when occluded in `smart` mode; slide back up on desktop or when the pointer hits the bottom trigger strip.



## 7. UI & Settings Panel Specification

### Main Bar (`src/ui/bar.rs`)

* Full-width transparent container aligned to the bottom edge of the target monitor with `bottom_margin`.
* Islands arranged in three flex regions: `left`, `center`, `right`.
* Each island uses:
* Filled rounded rectangle (`bg_color` with `bg_alpha`, `corner_radius`).
* Subtle outer stroke (`border_width`, white/tint with `border_alpha`).
* Smooth hover highlight and click responsiveness.


* Right-clicking any island or clicking the settings button opens the Settings Panel.

### Settings Panel (`src/ui/settings.rs`)

Standalone lightweight floating window with 4 tabs:

1. **Appearance:** Sliders and pickers for `bg_color`, `bg_alpha`, `border_width`, `border_alpha`, `corner_radius`, `bar_height`, `bottom_margin`, `island_gap`. Changes preview live.
2. **Layout:** Checkboxes to toggle modules (`launcher`, `clock`, `system_stats`) and slot selectors (`left`, `center`, `right`).
3. **Behavior:** Mode selector (`always`, `autohide`, `smart`), `hide_delay_ms`, `trigger_height_px`, monitor selector.
4. **Presets:** `Save` (writes immediately to `config.toml`), `Revert` (reloads saved file), `Reset Defaults`.

## 8. Non-Functional Requirements

* **Performance:** UI redraw rate throttled when idle (e.g., 250-500ms or on input/animation frames); background polling runs off the UI thread.
* **Code Style:** Clean, modular, concise comments, no emoji/icons in terminal logs or source comments.
* **Compatibility:** Must build cleanly with `cargo build` and run cleanly under Ubuntu X11 (GNOME/Mutter).