# khoai-bar

A lightweight floating islands bar for Ubuntu on X11. It shows a launcher label,
clock, and CPU/RAM telemetry with optional CPU sparkline and RAM ring. It supports
transparent click-through gaps, monitor selection, configuration hot reload,
and `always`, `autohide`, and `smart` visibility modes.

## Run

Use an X11 session with the XRandR and Shape extensions available:

```sh
cargo run
```

On first run, the bar writes safe defaults to
`~/.config/khoai-bar/config.toml`. Edit that file to change the layout, colors,
monitor, and hide behavior. To restore visible appearance and behavior defaults:

```sh
cargo run -- --reset-ui
```

Right-click any island to toggle the four-tab Settings Panel. Left-click the
circular gear island to launch Ubuntu Settings. Appearance,
layout, and behavior changes preview immediately. Save writes
`config.toml`; Revert reloads it; Reset Defaults previews the defaults.
The App Dock appears after the clock by default. It shows pinned apps and
running X11 windows; click an app to focus or launch it. Configure pins with
`modules.dock.pinned` using desktop IDs or executable names. An empty list
uses GNOME favorite apps when available.

The System & Presets tab can apply or remove a managed GTK theme in
`~/.config/gtk-3.0/gtk.css` and `~/.config/gtk-4.0/gtk.css`. Enabling GTK sync
also applies the theme on Save. Existing CSS outside the marked block remains
in place, and the first write backs up an existing file to `gtk.css.bak`.
