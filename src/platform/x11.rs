use crate::config::Config;
use std::collections::HashSet;
use std::error::Error;
use std::sync::mpsc;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::shape::{ConnectionExt as ShapeExt, SK, SO};
use x11rb::protocol::xinput::{
    ConnectionExt as XInputExt, EventMask as XIEventMaskEntry, XIEventMask,
};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ClipOrdering,
    ConnectionExt as XProtoExt, EventMask, InputFocus, PropMode, Rectangle, Window,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperExt;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

impl Monitor {
    fn intersects(self, x: i32, y: i32, width: u16, height: u16) -> bool {
        x < i32::from(self.x) + i32::from(self.width)
            && x + i32::from(width) > i32::from(self.x)
            && y < i32::from(self.y) + i32::from(self.height)
            && y + i32::from(height) > i32::from(self.y)
    }

    fn pointer_zones(self, x: i16, y: i16, config: &Config, scale: f32) -> PointerZones {
        let x = i32::from(x);
        let y = i32::from(y);
        let left = i32::from(self.x);
        let top = i32::from(self.y);
        let bottom = top + i32::from(self.height);
        if x < left || x >= left + i32::from(self.width) || y < top || y >= bottom {
            return PointerZones::default();
        }

        let trigger_top = (bottom - i32::from(config.behavior.trigger_height_px)).max(top);
        let keep_height = ((config.appearance.bar_height + 2.0 * config.appearance.bottom_margin)
            * scale)
            .ceil() as i32
            + 8;
        let keep_top = (bottom - keep_height).max(top);
        PointerZones {
            trigger: y >= trigger_top,
            keep_open: y >= keep_top,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerZones {
    pub trigger: bool,
    pub keep_open: bool,
}

struct Atoms {
    window_type: Atom,
    dock: Atom,
    state: Atom,
    skip_taskbar: Atom,
    skip_pager: Atom,
    maximized_vert: Atom,
    maximized_horz: Atom,
    fullscreen: Atom,
    strut: Atom,
    strut_partial: Atom,
    client_list: Atom,
    active_window: Atom,
    close_window: Atom,
    normal: Atom,
    wm_class: Atom,
    net_wm_name: Atom,
    utf8_string: Atom,
    wm_pid: Atom,
}

impl Atoms {
    fn new(conn: &RustConnection) -> Result<Self> {
        let atom = |name: &str| -> Result<Atom> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        Ok(Self {
            window_type: atom("_NET_WM_WINDOW_TYPE")?,
            dock: atom("_NET_WM_WINDOW_TYPE_DOCK")?,
            state: atom("_NET_WM_STATE")?,
            skip_taskbar: atom("_NET_WM_STATE_SKIP_TASKBAR")?,
            skip_pager: atom("_NET_WM_STATE_SKIP_PAGER")?,
            maximized_vert: atom("_NET_WM_STATE_MAXIMIZED_VERT")?,
            maximized_horz: atom("_NET_WM_STATE_MAXIMIZED_HORZ")?,
            fullscreen: atom("_NET_WM_STATE_FULLSCREEN")?,
            strut: atom("_NET_WM_STRUT")?,
            strut_partial: atom("_NET_WM_STRUT_PARTIAL")?,
            client_list: atom("_NET_CLIENT_LIST")?,
            active_window: atom("_NET_ACTIVE_WINDOW")?,
            close_window: atom("_NET_CLOSE_WINDOW")?,
            normal: atom("_NET_WM_WINDOW_TYPE_NORMAL")?,
            wm_class: atom("WM_CLASS")?,
            net_wm_name: atom("_NET_WM_NAME")?,
            utf8_string: atom("UTF8_STRING")?,
            wm_pid: atom("_NET_WM_PID")?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWindow {
    pub id: Window,
    pub class: String,
    pub title: String,
    pub active: bool,
}

pub struct X11Platform {
    conn: RustConnection,
    root: Window,
    root_height: u16,
    atoms: Atoms,
    pub monitor: Monitor,
    window: Option<Window>,
    input_rects: Vec<Rectangle>,
    input_initialized: bool,
    raw_buttons_enabled: bool,
    last_buttons_down: bool,
    launcher_focused: bool,
    focus_before_launcher: Option<Window>,
}

#[derive(Default)]
struct SuperTap {
    down: HashSet<u32>,
    held: Option<(u32, bool)>,
}

impl SuperTap {
    fn press(&mut self, key: u32, is_super: bool) {
        if is_super {
            if self.held.is_none() {
                self.held = Some((key, self.down.is_empty()));
            } else if self.held.is_some_and(|(held, _)| held != key) {
                self.held = self.held.map(|(held, _)| (held, false));
            }
        } else {
            self.held = self.held.map(|(held, _)| (held, false));
        }
        self.down.insert(key);
    }

    fn release(&mut self, key: u32, is_super: bool) -> bool {
        self.down.remove(&key);
        is_super
            && self
                .held
                .take()
                .is_some_and(|(held, alone)| held == key && alone)
    }
}

impl X11Platform {
    pub fn spawn_super_listener() -> mpsc::Receiver<()> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let listen = || -> Result<()> {
                let (conn, screen_num) = x11rb::connect(None)?;
                let root = conn.setup().roots[screen_num].root;
                let setup = conn.setup();
                let count = setup.max_keycode - setup.min_keycode + 1;
                let mapping = conn
                    .get_keyboard_mapping(setup.min_keycode, count)?
                    .reply()?;
                if mapping.keysyms_per_keycode == 0 {
                    return Err(std::io::Error::other("X11 keyboard mapping is empty").into());
                }
                let mut super_keys = HashSet::new();
                for (index, syms) in mapping
                    .keysyms
                    .chunks(usize::from(mapping.keysyms_per_keycode))
                    .enumerate()
                {
                    if syms.iter().any(|sym| *sym == 0xffeb || *sym == 0xffec) {
                        super_keys.insert(u32::from(setup.min_keycode) + index as u32);
                    }
                }
                conn.xinput_xi_query_version(2, 0)?.reply()?;
                conn.xinput_xi_select_events(
                    root,
                    &[XIEventMaskEntry {
                        deviceid: 1,
                        mask: vec![XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE],
                    }],
                )?
                .check()?;
                conn.flush()?;
                // Release GNOME's overlay binding with: gsettings set org.gnome.mutter overlay-key ''
                let mut tap = SuperTap::default();
                loop {
                    match conn.wait_for_event()? {
                        Event::XinputRawKeyPress(event) => {
                            tap.press(event.detail, super_keys.contains(&event.detail));
                        }
                        Event::XinputRawKeyRelease(event) => {
                            if tap.release(event.detail, super_keys.contains(&event.detail))
                                && sender.send(()).is_err()
                            {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                Ok(())
            };
            if let Err(error) = listen() {
                eprintln!("khoai-bar: Super key listener failed: {error}");
            }
        });
        receiver
    }

    pub fn spawn_window_closer() -> mpsc::SyncSender<Window> {
        let (sender, receiver) = mpsc::sync_channel(32);
        std::thread::spawn(move || {
            let close = || -> Result<()> {
                let (conn, screen_num) = x11rb::connect(None)?;
                let root = conn.setup().roots[screen_num].root;
                let atom = conn.intern_atom(false, b"_NET_CLOSE_WINDOW")?.reply()?.atom;
                while let Ok(window) = receiver.recv() {
                    let event = ClientMessageEvent::new(
                        32,
                        window,
                        atom,
                        ClientMessageData::from([0, 2, 0, 0, 0]),
                    );
                    conn.send_event(
                        false,
                        root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        event,
                    )?;
                    conn.flush()?;
                }
                Ok(())
            };
            if let Err(error) = close() {
                eprintln!("khoai-bar: window close worker failed: {error}");
            }
        });
        sender
    }

    pub fn connect(monitor_name: &str) -> Result<Self> {
        let (conn, screen_num) = x11rb::connect(None)?;
        conn.shape_query_version()?.reply()?;
        let root = conn.setup().roots[screen_num].root;
        let root_height = conn.setup().roots[screen_num].height_in_pixels;
        let atoms = Atoms::new(&conn)?;
        let monitor = select_monitor(&conn, root, monitor_name)?;
        let raw_buttons_enabled = conn
            .xinput_xi_query_version(2, 0)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|version| version.major_version >= 2)
            && conn
                .xinput_xi_select_events(
                    root,
                    &[XIEventMaskEntry {
                        deviceid: 1,
                        mask: vec![XIEventMask::RAW_BUTTON_PRESS],
                    }],
                )
                .is_ok_and(|cookie| cookie.check().is_ok());
        if raw_buttons_enabled {
            conn.flush()?;
        }
        Ok(Self {
            conn,
            root,
            root_height,
            atoms,
            monitor,
            window: None,
            input_rects: Vec::new(),
            input_initialized: false,
            raw_buttons_enabled,
            last_buttons_down: false,
            launcher_focused: false,
            focus_before_launcher: None,
        })
    }

    pub fn select_monitor(&mut self, monitor_name: &str) -> Result<bool> {
        let next = select_monitor(&self.conn, self.root, monitor_name)?;
        let changed = next != self.monitor;
        self.monitor = next;
        Ok(changed)
    }

    pub fn attach(&mut self, window: Window, config: &Config, scale: f32) -> Result<()> {
        self.window = Some(window);
        let hints = self
            .conn
            .get_property(false, window, AtomEnum::WM_HINTS, AtomEnum::WM_HINTS, 0, 9)?
            .reply()?;
        let mut values: Vec<u32> = hints.value32().into_iter().flatten().collect();
        values.resize(9, 0);
        values[0] |= 1;
        values[1] = 1;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_HINTS,
            AtomEnum::WM_HINTS,
            &values,
        )?;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms.window_type,
            AtomEnum::ATOM,
            &[self.atoms.dock],
        )?;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms.state,
            AtomEnum::ATOM,
            &[self.atoms.skip_taskbar, self.atoms.skip_pager],
        )?;
        self.update_strut(config, scale, false)?;
        self.set_input_rects(&[])?;
        self.conn.flush()?;
        Ok(())
    }

    pub fn set_launcher_focus(&mut self, open: bool) -> Result<()> {
        if open == self.launcher_focused {
            return Ok(());
        }
        if open {
            let Some(window) = self.window else {
                return Ok(());
            };
            self.focus_before_launcher = self
                .conn
                .get_property(
                    false,
                    self.root,
                    self.atoms.active_window,
                    AtomEnum::WINDOW,
                    0,
                    1,
                )?
                .reply()?
                .value32()
                .and_then(|mut values| values.next())
                .filter(|previous| *previous != window);
            self.conn
                .set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)?;
            self.conn.flush()?;
        } else {
            self.launcher_focused = false;
            if let Some(previous) = self.focus_before_launcher.take() {
                self.activate_window(previous)?;
            }
            return Ok(());
        }
        self.launcher_focused = true;
        Ok(())
    }

    pub fn forget_launcher_focus(&mut self) {
        self.focus_before_launcher = None;
    }

    pub fn update_strut(&self, config: &Config, scale: f32, manual_hidden: bool) -> Result<()> {
        let Some(window) = self.window else {
            return Ok(());
        };
        let reserve = bottom_strut(self.root_height, self.monitor, config, scale, manual_hidden);
        let start_x = i32::from(self.monitor.x).max(0) as u32;
        let end_x = (i32::from(self.monitor.x) + i32::from(self.monitor.width) - 1).max(0) as u32;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms.strut_partial,
            AtomEnum::CARDINAL,
            &[0, 0, 0, reserve, 0, 0, 0, 0, 0, 0, start_x, end_x],
        )?;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms.strut,
            AtomEnum::CARDINAL,
            &[0, 0, 0, reserve],
        )?;
        self.conn.flush()?;
        Ok(())
    }

    pub fn set_input_rects(&mut self, rects: &[Rectangle]) -> Result<()> {
        if self.input_initialized
            && self.input_rects.len() == rects.len()
            && self.input_rects.iter().zip(rects).all(|(a, b)| {
                a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height
            })
        {
            return Ok(());
        }
        let Some(window) = self.window else {
            return Ok(());
        };
        self.conn.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            rects,
        )?;
        self.input_rects = rects.to_vec();
        self.input_initialized = true;
        self.conn.flush()?;
        Ok(())
    }

    pub fn pointer_zones(&self, config: &Config, scale: f32) -> Result<PointerZones> {
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        if !pointer.same_screen {
            return Ok(PointerZones::default());
        }
        Ok(self
            .monitor
            .pointer_zones(pointer.root_x, pointer.root_y, config, scale))
    }

    pub fn pointer_position(&self) -> Result<(i16, i16)> {
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        Ok((pointer.root_x, pointer.root_y))
    }

    pub fn poll_button_presses(&mut self) -> Result<Vec<(i16, i16)>> {
        let mut presses = Vec::new();
        while let Some(event) = self.conn.poll_for_event()? {
            if let Event::XinputRawButtonPress(event) = event {
                if event.detail == 1 || event.detail == 3 {
                    presses.push(self.pointer_position()?);
                }
            }
        }
        if !self.raw_buttons_enabled {
            let pointer = self.conn.query_pointer(self.root)?.reply()?;
            let mask: u16 = pointer.mask.into();
            let buttons = u16::from(x11rb::protocol::xproto::KeyButMask::BUTTON1)
                | u16::from(x11rb::protocol::xproto::KeyButMask::BUTTON3);
            let down = mask & buttons != 0;
            if down && !self.last_buttons_down {
                presses.push((pointer.root_x, pointer.root_y));
            }
            self.last_buttons_down = down;
        }
        Ok(presses)
    }

    pub fn has_maximized_window(&self) -> Result<bool> {
        let list = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.client_list,
                AtomEnum::WINDOW,
                0,
                u32::MAX,
            )?
            .reply()?;
        for window in list.value32().into_iter().flatten() {
            if Some(window) == self.window {
                continue;
            }
            let Ok(state) = self
                .conn
                .get_property(false, window, self.atoms.state, AtomEnum::ATOM, 0, 64)?
                .reply()
            else {
                continue;
            };
            let atoms: Vec<_> = state.value32().into_iter().flatten().collect();
            let maximized = atoms.contains(&self.atoms.fullscreen)
                || (atoms.contains(&self.atoms.maximized_vert)
                    && atoms.contains(&self.atoms.maximized_horz));
            if !maximized {
                continue;
            }
            let Ok(geometry) = self.conn.get_geometry(window)?.reply() else {
                continue;
            };
            let Ok(position) = self
                .conn
                .translate_coordinates(window, self.root, 0, 0)?
                .reply()
            else {
                continue;
            };
            if self.monitor.intersects(
                i32::from(position.dst_x),
                i32::from(position.dst_y),
                geometry.width,
                geometry.height,
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn app_windows(&self) -> Result<Vec<AppWindow>> {
        let list = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.client_list,
                AtomEnum::WINDOW,
                0,
                u32::MAX,
            )?
            .reply()?;
        let active = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.active_window,
                AtomEnum::WINDOW,
                0,
                1,
            )?
            .reply()?
            .value32()
            .and_then(|mut values| values.next());
        let mut windows = Vec::new();
        for id in list.value32().into_iter().flatten() {
            if Some(id) == self.window {
                continue;
            }
            let own_pid = self
                .conn
                .get_property(false, id, self.atoms.wm_pid, AtomEnum::CARDINAL, 0, 1)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .and_then(|reply| reply.value32().and_then(|mut values| values.next()))
                == Some(std::process::id());
            if own_pid {
                continue;
            }
            let Ok(types) = self
                .conn
                .get_property(false, id, self.atoms.window_type, AtomEnum::ATOM, 0, 32)?
                .reply()
            else {
                continue;
            };
            if types.value32().is_some_and(|values| {
                let values: Vec<_> = values.collect();
                !values.is_empty() && !values.contains(&self.atoms.normal)
            }) {
                continue;
            }
            let skip_taskbar = self
                .conn
                .get_property(false, id, self.atoms.state, AtomEnum::ATOM, 0, 32)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .and_then(|reply| {
                    reply.value32().map(|values| {
                        values
                            .into_iter()
                            .any(|atom| atom == self.atoms.skip_taskbar)
                    })
                })
                .unwrap_or(false);
            if skip_taskbar {
                continue;
            }
            let Ok(class) = self
                .conn
                .get_property(false, id, self.atoms.wm_class, AtomEnum::STRING, 0, 128)?
                .reply()
            else {
                continue;
            };
            let names: Vec<_> = class
                .value
                .split(|byte| *byte == 0)
                .filter(|part| !part.is_empty())
                .collect();
            let class = names
                .last()
                .map(|name| String::from_utf8_lossy(name).into_owned())
                .unwrap_or_default();
            let title = self
                .conn
                .get_property(
                    false,
                    id,
                    self.atoms.net_wm_name,
                    self.atoms.utf8_string,
                    0,
                    256,
                )
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .filter(|reply| !reply.value.is_empty())
                .map(|reply| String::from_utf8_lossy(&reply.value).into_owned())
                .or_else(|| {
                    self.conn
                        .get_property(false, id, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256)
                        .ok()
                        .and_then(|cookie| cookie.reply().ok())
                        .map(|reply| String::from_utf8_lossy(&reply.value).into_owned())
                })
                .unwrap_or_else(|| class.clone());
            let class = if class.is_empty() {
                title.clone()
            } else {
                class
            };
            if class.is_empty() {
                continue;
            }
            windows.push(AppWindow {
                id,
                class,
                title,
                active: Some(id) == active,
            });
        }
        Ok(windows)
    }

    pub fn activate_window(&self, window: Window) -> Result<()> {
        let event = ClientMessageEvent::new(
            32,
            window,
            self.atoms.active_window,
            ClientMessageData::from([1, 0, 0, 0, 0]),
        );
        self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    pub fn close_windows(&self, windows: &[Window]) -> Result<()> {
        for &window in windows {
            let event = ClientMessageEvent::new(
                32,
                window,
                self.atoms.close_window,
                ClientMessageData::from([0, 2, 0, 0, 0]),
            );
            self.conn.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )?;
        }
        self.conn.flush()?;
        Ok(())
    }
}

fn bottom_strut(
    root_height: u16,
    monitor: Monitor,
    config: &Config,
    scale: f32,
    manual_hidden: bool,
) -> u32 {
    if config.behavior.hide_mode != "always"
        && (config.behavior.hide_mode != "manual" || manual_hidden)
    {
        return 0;
    }
    let monitor_bottom = i32::from(monitor.y) + i32::from(monitor.height);
    let offset_from_root_bottom = (i32::from(root_height) - monitor_bottom).max(0) as u32;
    offset_from_root_bottom
        + ((config.appearance.bar_height + 2.0 * config.appearance.bottom_margin) * scale).ceil()
            as u32
}

fn select_monitor(conn: &RustConnection, root: Window, wanted: &str) -> Result<Monitor> {
    let reply = conn.randr_get_monitors(root, true)?.reply()?;
    let mut primary = None;
    let mut named = None;
    for info in reply
        .monitors
        .into_iter()
        .filter(|info| info.width > 0 && info.height > 0)
    {
        let monitor = Monitor {
            x: info.x,
            y: info.y,
            width: info.width,
            height: info.height,
        };
        if info.primary {
            primary = Some(monitor);
        }
        if wanted != "primary" {
            let monitor_name = conn.get_atom_name(info.name)?.reply()?.name;
            let direct_match = monitor_name == wanted.as_bytes();
            let mut output_match = false;
            for output in info.outputs {
                if let Ok(reply) = conn.randr_get_output_info(output, 0)?.reply() {
                    output_match |= reply.name == wanted.as_bytes();
                }
            }
            if direct_match || output_match {
                named = Some(monitor);
            }
        } else if named.is_none() {
            named = Some(monitor);
        }
    }
    named
        .filter(|_| wanted != "primary")
        .or(primary)
        .or(named)
        .ok_or_else(|| "XRandR reported no active monitor".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn super_tap_ignores_chords_in_either_key_order() {
        let mut tap = SuperTap::default();
        tap.press(133, true);
        assert!(tap.release(133, true));
        tap.press(133, true);
        tap.press(23, false);
        tap.release(23, false);
        assert!(!tap.release(133, true));
        tap.press(23, false);
        tap.press(133, true);
        assert!(!tap.release(133, true));
        tap.release(23, false);
    }

    #[test]
    fn strut_uses_root_edge_offset_for_stacked_monitors() {
        let mut config = Config::default();
        config.behavior.hide_mode = "always".into();
        let monitor = Monitor {
            x: 200,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert_eq!(bottom_strut(2160, monitor, &config, 1.0, false), 1156);
        assert_eq!(bottom_strut(2160, monitor, &config, 1.0, true), 1156);
        config.behavior.hide_mode = "smart".into();
        assert_eq!(bottom_strut(2160, monitor, &config, 1.0, false), 0);
        config.behavior.hide_mode = "autohide".into();
        assert_eq!(bottom_strut(2160, monitor, &config, 1.0, false), 0);
        config.behavior.hide_mode = "manual".into();
        assert_eq!(bottom_strut(2160, monitor, &config, 1.0, false), 1156);
        assert_eq!(bottom_strut(2160, monitor, &config, 1.0, true), 0);
    }

    #[test]
    fn pointer_zones_use_fixed_monitor_coordinates() {
        let config = Config::default();
        let monitor = Monitor {
            x: 1920,
            y: 1080,
            width: 1920,
            height: 1080,
        };
        assert_eq!(
            monitor.pointer_zones(2000, 2159, &config, 1.0),
            PointerZones {
                trigger: true,
                keep_open: true,
            }
        );
        assert_eq!(
            monitor.pointer_zones(2000, 2076, &config, 1.0),
            PointerZones {
                trigger: false,
                keep_open: true,
            }
        );
        assert_eq!(
            monitor.pointer_zones(2000, 2075, &config, 1.0),
            PointerZones::default()
        );
        assert_eq!(
            monitor.pointer_zones(1919, 2159, &config, 1.0),
            PointerZones::default()
        );
    }

    #[test]
    fn keep_open_zone_scales_with_bar_height() {
        let config = Config::default();
        let monitor = Monitor {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert!(monitor.pointer_zones(100, 920, &config, 2.0).keep_open);
        assert!(!monitor.pointer_zones(100, 919, &config, 2.0).keep_open);
    }
}
