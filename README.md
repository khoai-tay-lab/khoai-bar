# khoai-bar

A lightweight floating islands bar for Ubuntu on X11. It centers an App Dock on the
monitor and shows compact media, clock, and system status islands. It supports
transparent click-through gaps, monitor selection, configuration hot reload,
and `manual`, `always`, `autohide`, and `smart` visibility modes.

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

The App Dock stays at the monitor's horizontal center. Its grid button sends
the GNOME Applications shortcut through X11, and app icons focus or launch X11 windows. Configure pins with
`modules.dock.pinned` using desktop IDs or executable names. An empty list
uses GNOME favorite apps when available.

The left telemetry island shows CPU and RAM. The right status island shows
battery, Wi-Fi, Bluetooth, and volume. Hover
Wi-Fi for the SSID, click Bluetooth to toggle power, and click or scroll volume
to mute or adjust it. The clock opens Dashboard. The far-right Hide/Pin button
controls manual visibility. The launcher, Fish, and Ubuntu Settings button are
off by default and can be enabled in `config.toml`. Right-clicking islands does
not open Settings.

The retained Settings Panel's System & Presets tab can apply or remove a managed GTK theme in
`~/.config/gtk-3.0/gtk.css` and `~/.config/gtk-4.0/gtk.css`. Enabling GTK sync
also applies the theme on Save. Existing CSS outside the marked block remains
in place, and the first write backs up an existing file to `gtk.css.bak`.
