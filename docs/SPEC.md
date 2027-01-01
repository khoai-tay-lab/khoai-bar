# khoai-bar Specification

## 1. Overview
`khoai-bar` is a lightweight, personal floating "islands" taskbar written in Rust for Ubuntu running on X11 (GNOME/Mutter). Inspired by Smooth, it groups desktop controls, clock, media, and system telemetry into rounded translucent pill islands anchored along the bottom edge of the screen.

Primary design goals:
- Low memory and CPU overhead (single lightweight native process).
- Clean modular architecture separating X11 platform logic, background data collectors, configuration, and UI rendering.
- Live customization through hot-reloaded TOML configuration; Settings Panel code remains available for a future entry point.
- Designed strictly for X11 so it coexists cleanly with `khoai-fish` and standard desktop windows.

## 2. Scope & Roadmap

### v0.1 (Foundation)
- Full-width transparent bottom dock window on X11 with rounded floating pill islands.
- X11 integration: dock hints, dynamic bottom struts, XRandR primary monitor detection, and Shape extension click-through for empty gaps.
- Hot-reloaded `~/.config/khoai-bar/config.toml` and `--reset-ui` CLI recovery flag.
- Background `sysinfo` collector (CPU, RAM) and live clock/date island.
- Interactive Settings Panel (Appearance, Layout, Behavior, System & Presets).
- CPU sparkline, RAM ring, and optional GTK3/GTK4 theme sync.
- Smart Auto-hide (`always`, `autohide`, `smart` modes).

### v0.2 (Media, System & Personal Ecosystem)
- `zbus` background collectors poll MPRIS players on the session bus every second and the UPower display battery on the system bus every five seconds. Missing services and devices leave the corresponding UI empty.
- The fixed-width Media pill cycles active player titles and artwork. Its card lists multiple sources, opens one source directly, and offers per-source volume plus painted playback controls. The system stats island shows battery percentage and charge state when a battery is present.
- Clicking the clock morphs its island into an in-place Date/Time card with a live clock, navigable calendar, Today card, and saved GNOME World Clocks. Media has its own card. Escape, a second pill click, or a click outside closes the active card.
- An optional `khoai-fish` pill checks the exact process name and toggles it with SIGTERM or a detached spawn.

## 3. Tech Stack
- **Language:** Rust (2021 edition)
- **UI Framework:** `eframe` / `egui`
- **X11 Integration:** `x11rb` (core protocol, XRandR, Shape extension)
- **Telemetry:** `sysinfo` (CPU, RAM)
- **Time:** `chrono`
- **D-Bus:** `zbus` (blocking calls on worker threads)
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
    │   └── x11.rs              # XRandR geometry, dock hints, struts, Shape click-through, window tracking
    ├── collectors/
    │   ├── mod.rs
    │   ├── system.rs           # Background CPU/RAM telemetry
    │   ├── media.rs            # Session bus MPRIS polling and commands
    │   ├── apps.rs             # Desktop entries, favorites, icon paths, detached launch
    │   ├── power.rs            # System bus UPower polling
    │   ├── status.rs           # Wi-Fi, Bluetooth, and audio polling and commands
    │   └── fish.rs             # Process status and detached toggle
    ├── theme/
    │   ├── mod.rs
    │   └── gtk.rs             # Managed GTK3/GTK4 CSS blocks and backups
    └── ui/
        ├── mod.rs
        ├── bar.rs              # Main islands rendering, hover feedback, hide/show slide animation
        ├── settings.rs         # Floating Settings Panel (tabs, live preview, save/reset)
        └── dashboard.rs        # In-place clock, timer, and calendar card

```

## 5. Configuration Schema (`~/.config/khoai-bar/config.toml`)

```toml
[appearance]
theme_preset = "dark_glass" # "dark_glass" | "light_glass" | "custom"
bg_color = "#14141d"
bg_alpha = 0.78
text_color = "#cdd6f4"
accent_color = "#b4befe"
border_width = 1.0
border_alpha = 0.09
corner_radius = 28.0
bar_height = 56.0
bottom_margin = 10.0
island_gap = 14.0
edge_margin = 20.0

[theme]
sync_gtk = false

[behavior]
hide_mode = "manual"        # "manual" | "always" | "autohide" | "smart"
hide_delay_ms = 200
trigger_height_px = 4
monitor = "primary"         # "primary" or XRandR output name

[layout]
left = ["media", "telemetry"]
center = ["dock"]
right = ["system_stats", "clock"]

[modules.launcher]
enabled = false
label = "Khoai"

[modules.clock]
enabled = true
format = "%H:%M"

[modules.system_stats]
enabled = true
show_cpu = true
show_ram = true
show_sparkline = true
show_ram_ring = true
refresh_interval_ms = 1000

[modules.media]
enabled = true
max_title_len = 20

[modules.battery]
enabled = true

[modules.khoai_fish]
enabled = false
command = "khoai-fish"

[modules.dock]
enabled = true
pinned = []                # Desktop IDs or executable names; empty uses GNOME favorites
icon_size = 40.0

[modules.settings_button]
enabled = false

```

### Recovery & Safety

* If `config.toml` does not exist on startup, generate it with safe defaults.
* If `config.toml` fails to parse, log a concise warning to stderr and fall back to defaults without crashing.
* Running `khoai-bar --reset-ui` overwrites `appearance` and `behavior` with safe visible defaults (`bg_alpha = 0.78`, `hide_mode = "manual"`, valid dimensions).
* Newly added fields use serde defaults so older configuration files continue to load.

## 6. X11 Platform Specification

1. **Monitor Detection:**
* Query XRandR to locate the target monitor geometry `(x, y, width, height)`.
* Default to the primary monitor; never assume origin is `(0, 0)` in multi-monitor setups.


2. **Window Hints:**
* Set `_NET_WM_WINDOW_TYPE` to `_NET_WM_WINDOW_TYPE_DOCK`.
* Set `_NET_WM_STATE` to include `_NET_WM_STATE_SKIP_TASKBAR` and `_NET_WM_STATE_SKIP_PAGER`.
* Keep window frameless, transparent (`clear_color = [0.0, 0.0, 0.0, 0.0]`), and always on top.


3. **Dynamic Struts (`_NET_WM_STRUT_PARTIAL`):**
* `hide_mode == "always"`: Reserve `bar_height + 2 × bottom_margin` pixels along the bottom edge of the target monitor, leaving equal space above and below the pills.
* `hide_mode == "autohide"` or `"smart"`: Set bottom strut to `0` so maximized/fullscreen windows can use 100% of the screen height.
* `hide_mode == "manual"`: Reserve `bar_height + 2 × bottom_margin` while pinned open. Clicking Hide clears the strut; clicking Pin after a temporary reveal restores it. The manual hidden state starts false and is not persisted.


4. **Click-Through (X11 Shape Extension):**
* Compute bounding rectangles for every rendered island during each layout pass. The transparent margins above and below the centered pills are excluded from Shape `Input`.
* Apply Shape `Input` rectangles to the X11 window whenever island positions/sizes change so clicks on empty transparent gaps pass directly to windows underneath.
* When hidden, keep only a thin bottom trigger strip (`trigger_height_px`) active for pointer detection. While sliding, use stationary island input rectangles to avoid hover bounce.


5. **Smart Auto-hide Detection:**
* Poll active/top-level X11 windows periodically (lightweight check) to detect if any window on the target monitor is maximized vertically/both or fullscreen.
* Slide bar down when occluded in `smart` mode; slide back up on desktop or when the pointer hits the bottom trigger strip.
* In `manual` mode, the bar remains visible until Hide is clicked. A hidden bar opens from the global-pointer trigger zone, remains open within the keep-open zone, and slides down after `hide_delay_ms` outside that zone.



## 7. UI & Settings Panel Specification

### Main Bar (`src/ui/bar.rs`)

* Full-width transparent container aligned to the bottom edge of the target monitor. Islands sit at `bottom_margin` from both the top and bottom edges of the reserved band.
* The App Dock is centered at half the monitor width. Other center-slot modules sit to its left. Left and right groups use the same `edge_margin`, with the manual Hide/Pin control last on the right.
* Dock icons, the grid button, media controls, status graphics and text, the clock, and the Hide/Pin icon are aligned to each island midpoint. The clock shows a compact weekday and date beside the configured time format.
* Each island uses:
* Equal-height filled pills (`bg_color` with `bg_alpha`, `corner_radius` capped at half the bar height).
* Subtle outer stroke (`border_width`, white/tint with `border_alpha`).
* A very low-alpha hover tint over the base dark fill and a soft border change on collapsed islands; the expanded Clock card has no whole-card hover tint.


* Right-clicking an island has no Settings action. The optional circular gear button launches `gnome-control-center` when `modules.settings_button.enabled` is true.
* In manual mode, a circular Hide/Pin button is the far-right island. Its width and height equal `bar_height`, its corner radius is half that height, and its painted icon is centered. It participates in the Shape input mask and shows `Hide taskbar` or `Pin taskbar` on hover.
* The separate telemetry island paints CPU percentage and optional sparkline, plus RAM percentage and optional ring. It defaults to the left beside media. The CPU label reserves enough width for `100%` so the sparkline stays fixed as the value changes.
* The right system status island paints the battery icon and percentage when present, Wi-Fi signal, Bluetooth state, and speaker with volume percentage. Wi-Fi hover shows SSID; Bluetooth click toggles power; volume click mutes and scroll adjusts it. Status commands run on a worker thread.
* Enabled media and `khoai-fish` pills appear when applicable. Media defaults to the left region; `khoai-fish` is disabled by default. Their region can be changed in Layout. The Media pill appears only for a titled MPRIS source after its artwork texture loads.
* The Media pill is 208 points wide. Its title and artwork cycle every four seconds when several valid MPRIS sources are present. Local `file://` artwork and optional HTTP artwork are read and decoded on a background worker, cached, center-cropped inside the rounded pill or card, and covered by a 60% black scrim. Smooth dark glass remains underneath. Thumbnail backgrounds crossfade over 280 ms; title and artist fade and slide five points into place.
* The Media card has a fixed 384-point target width. One valid source opens in Detail view; multiple valid sources open in List view with four visible rows and a scrollbar only beyond four. A row opens Detail view, and its back control reaches the list even with one source. Sources without a nonempty track title and loaded artwork stay out of the list. PulseAudio and PipeWire output streams are matched only for per-source volume.
* Detail shows title, artist, a painted Smooth volume track with a fixed-width tabular percentage, and supported vector playback controls. Volume targets a matched sink input by PID, application name, or process binary through `pactl` or `wpctl`; MPRIS Volume is used only when no matching sink input exists. All audio commands run on a worker.
* The App Dock combines pins with normal X11 windows, prefers high-resolution PNG icons and scalable SVG fallback, and scales them into larger, vertically centered square boxes with balanced padding and linear filtering. Icon pixels outside rounded corners are alpha masked. A separator sits at the exact midpoint between the last pinned app box and the first temporary running app box. Open unfocused apps have a subtle translucent background and a short muted underline; the focused running app has a stronger background and a wider brighter underline. Underlines are painted near the pill bottom without moving icon centers or adding layout space. Clicking an app focuses or launches it. Its 2x2 grid button sends the GNOME Applications shortcut through XTest, with command fallbacks. Its island participates in the Shape input mask.
* The UI loads an installed system TTF with Vietnamese glyph coverage before painting text.
* Battery appears inside system stats when the battery and system stats modules are enabled and UPower reports a present primary battery.
* Clicking the clock morphs its pill into a Date/Time card in the bar viewport. Every collapsed row island keeps its configured `bar_height` and stays at `viewport_height - bottom_margin - bar_height` while the viewport grows upward. The expanded clock card keeps its right edge anchored and grows left and upward; a left-half card keeps its left edge anchored and grows right. Only islands in the expansion direction slide outward, returning when it closes. The clock's collapsed date and time disappear during expansion, replaced by a large live clock, full date, calendar, and timer. Card width stays within 300 to 460 points when monitor space permits, and card height follows measured content with a narrow empty bottom click strip. The card fill becomes slightly more opaque than the other islands. The morph uses Smooth analytical springs (opening omega 15, damping 0.78; closing omega 19, damping 1), preserving position and velocity across interruption for x, y, width, height, and corner radius. The X11 Shape input mask includes only the pills, card, and existing trigger strip; empty space remains click-through. The bottom strut still reserves only the collapsed bar height. Global X11 button observation closes the card on left or right clicks outside the card and clock pill without consuming the external click.

### Settings Panel (`src/ui/settings.rs`)

Standalone lightweight floating window with 4 tabs:

1. **Appearance:** Dark Glass, Light Glass, and Custom presets, hex inputs and color pickers for `bg_color`, `text_color`, and `accent_color`, plus live sliders for `bg_alpha`, `border_width`, `border_alpha`, `corner_radius`, `bar_height`, `bottom_margin`, `island_gap`, and `edge_margin`.
2. **Layout:** Checkboxes to toggle modules (`launcher`, `clock`, `system_stats`, `media`, `battery`, `khoai_fish`, `dock`, `settings_button`), the CPU sparkline and RAM ring, plus slot selectors for pill modules (`left`, `center`, `right`), including the separate CPU/RAM island. The dock stays centered. Media title length, dock icon size, and `khoai-fish` command are editable here.
3. **Behavior:** Mode selector (`manual`, `always`, `autohide`, `smart`), `hide_delay_ms`, `trigger_height_px`, monitor selector.
4. **System & Presets:** GTK sync on Save, Apply GTK Theme Now, Remove GTK Theme, Save, Revert, and Reset Defaults. Reset Defaults previews until saved.

The panel code remains available for a future entry point; no island opens it by right-click. When open, it runs in a separate native viewport and does not change the dock's X11 Shape mask. GTK rules are placed between `/* BEGIN KHOAI-BAR THEME */` and `/* END KHOAI-BAR THEME */` in GTK3 and GTK4 `gtk.css`; applying replaces only that block, removing strips it, and the first write creates `gtk.css.bak` when an unmarked file already exists.

### Dashboard (`src/ui/dashboard.rs`)

The Date/Time card is rounded and drawn inside the main bar viewport with the active appearance colors, a more opaque background, and a thin border. Its width is measured for the seven-column calendar and date; its height follows content with six reserved calendar rows plus balanced padding and a narrow empty bottom strip. Month navigation keeps card height steady, and content scrolls when the measured card exceeds monitor space. The collapsed clock text is hidden while expanded. A muted weekday and live time sit above the full date. Previous and next month buttons frame a Sunday-first calendar whose actual grid width is centered within the available card width. Adjacent-month days are dimmed and today has a solid indigo badge. The rounded dark slate Today and World Clocks cards share the inner width. World Clocks reads saved GNOME Clocks locations on a background worker and shows an Add world clocks button when empty, or city, current HH:MM, and signed local offset rows when populated. Clicking the World Clocks card queues a detached GNOME Clocks launch. Clicking the bottom strip, pressing Escape, clicking the clock again, or clicking outside closes the card.

## 8. Non-Functional Requirements

* **Performance:** UI redraw rate throttled when idle (e.g., 250-500ms or on input/animation frames); background polling runs off the UI thread.
* **Code Style:** Clean, modular, concise comments, no emoji/icons in terminal logs or source comments.
* **Compatibility:** Must build cleanly with `cargo build` and run cleanly under Ubuntu X11 (GNOME/Mutter).
