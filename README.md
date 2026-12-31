# khoai-bar

A lightweight floating islands bar for Ubuntu on X11. Phase 1 shows a launcher
label, clock, and CPU/RAM telemetry. It supports transparent click-through gaps,
monitor selection, configuration hot reload, and `always`, `autohide`, and `smart`
visibility modes.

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

Right-click an island to exercise the Settings Panel hook. The panel itself is
planned for a later phase.
