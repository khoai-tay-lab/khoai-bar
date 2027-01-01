use egui::{Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use resvg::{tiny_skia, usvg};

#[derive(Clone, Copy)]
pub enum Glyph {
    Battery { charging: bool },
    BatteryBolt,
    Speaker { percent: u8, muted: bool },
    Sun,
    Screenshot,
    Settings,
    Lock,
    Power,
    Wifi(u8),
    WifiOff,
    Bluetooth,
    BluetoothOff,
    Gauge,
    Performance,
    PowerSaver,
    NightLight,
    DarkStyle,
    Keyboard,
    Airplane,
    Rotate,
    Chevron,
    Check,
}

impl Glyph {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "battery" => Self::Battery { charging: false },
            "battery-charging" => Self::Battery { charging: true },
            "speaker" => Self::Speaker {
                percent: 100,
                muted: false,
            },
            "muted" => Self::Speaker {
                percent: 0,
                muted: true,
            },
            "sun" => Self::Sun,
            "screenshot" => Self::Screenshot,
            "settings" => Self::Settings,
            "lock" | "secure" => Self::Lock,
            "power" => Self::Power,
            "wifi" => Self::Wifi(100),
            "wifi-good" => Self::Wifi(65),
            "wifi-ok" => Self::Wifi(40),
            "wifi-weak" => Self::Wifi(15),
            "wifi-off" => Self::WifiOff,
            "bluetooth" => Self::Bluetooth,
            "bluetooth-off" => Self::BluetoothOff,
            "mode" => Self::Gauge,
            "performance" => Self::Performance,
            "power-saver" => Self::PowerSaver,
            "night" => Self::NightLight,
            "dark" => Self::DarkStyle,
            "keyboard" => Self::Keyboard,
            "airplane" => Self::Airplane,
            "rotate" => Self::Rotate,
            "chevron" => Self::Chevron,
            "check" => Self::Check,
            _ => return None,
        })
    }

    fn icon_name(self) -> &'static str {
        match self {
            Self::Battery { charging: true, .. } => "battery-charging",
            Self::Battery {
                charging: false, ..
            } => "battery",
            Self::BatteryBolt => "battery-bolt",
            Self::Speaker { muted: true, .. } | Self::Speaker { percent: 0, .. } => "volume-x",
            Self::Speaker {
                percent: 1..=33, ..
            } => "volume",
            Self::Speaker {
                percent: 34..=66, ..
            } => "volume-1",
            Self::Speaker { .. } => "volume-2",
            Self::Sun => "sun",
            Self::Screenshot => "camera",
            Self::Settings => "settings",
            Self::Lock => "lock",
            Self::Power => "power",
            Self::Wifi(0..=24) => "wifi-zero",
            Self::Wifi(25..=49) => "wifi-low",
            Self::Wifi(50..=74) => "wifi-high",
            Self::Wifi(_) => "wifi",
            Self::WifiOff => "wifi-off",
            Self::Bluetooth => "bluetooth",
            Self::BluetoothOff => "bluetooth-off",
            Self::Gauge | Self::Performance | Self::PowerSaver => "gauge",
            Self::NightLight | Self::DarkStyle => "moon",
            Self::Keyboard => "keyboard",
            Self::Airplane => "plane",
            Self::Rotate => "rotate-cw",
            Self::Chevron => "chevron-right",
            Self::Check => "check",
        }
    }
}

fn svg(name: &str) -> &'static [u8] {
    match name {
        "battery" => include_bytes!("../../assets/icons/battery.svg"),
        "battery-charging" => include_bytes!("../../assets/icons/battery-charging.svg"),
        "battery-bolt" => include_bytes!("../../assets/icons/battery-bolt.svg"),
        "volume-x" => include_bytes!("../../assets/icons/volume-x.svg"),
        "volume" => include_bytes!("../../assets/icons/volume.svg"),
        "volume-1" => include_bytes!("../../assets/icons/volume-1.svg"),
        "volume-2" => include_bytes!("../../assets/icons/volume-2.svg"),
        "sun" => include_bytes!("../../assets/icons/sun.svg"),
        "camera" => include_bytes!("../../assets/icons/camera.svg"),
        "settings" => include_bytes!("../../assets/icons/settings.svg"),
        "lock" => include_bytes!("../../assets/icons/lock.svg"),
        "power" => include_bytes!("../../assets/icons/power.svg"),
        "wifi" => include_bytes!("../../assets/icons/wifi.svg"),
        "wifi-high" => include_bytes!("../../assets/icons/wifi-high.svg"),
        "wifi-low" => include_bytes!("../../assets/icons/wifi-low.svg"),
        "wifi-zero" => include_bytes!("../../assets/icons/wifi-zero.svg"),
        "wifi-off" => include_bytes!("../../assets/icons/wifi-off.svg"),
        "bluetooth" => include_bytes!("../../assets/icons/bluetooth.svg"),
        "bluetooth-off" => include_bytes!("../../assets/icons/bluetooth-off.svg"),
        "gauge" => include_bytes!("../../assets/icons/gauge.svg"),
        "moon" => include_bytes!("../../assets/icons/moon.svg"),
        "keyboard" => include_bytes!("../../assets/icons/keyboard.svg"),
        "plane" => include_bytes!("../../assets/icons/plane.svg"),
        "rotate-cw" => include_bytes!("../../assets/icons/rotate-cw.svg"),
        "chevron-right" => include_bytes!("../../assets/icons/chevron-right.svg"),
        "check" => include_bytes!("../../assets/icons/check.svg"),
        _ => unreachable!("unknown bundled icon"),
    }
}

fn rasterize(name: &str, pixels: u32) -> Option<ColorImage> {
    let source = std::str::from_utf8(svg(name))
        .ok()?
        .replace("currentColor", "#ffffff");
    let tree = usvg::Tree::from_data(source.as_bytes(), &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(ColorImage::from_rgba_premultiplied(
        [pixels as usize, pixels as usize],
        pixmap.data(),
    ))
}

pub fn paint(painter: &Painter, glyph: Glyph, center: Pos2, size: f32, color: Color32) {
    let name = glyph.icon_name();
    let ctx = painter.ctx();
    let pixels_per_point = ctx.pixels_per_point();
    let pixels = (size * pixels_per_point).round().max(1.0) as u32;
    let key = Id::new(("lucide-svg", name, pixels));
    let texture = if let Some(texture) = ctx.data(|data| data.get_temp::<TextureHandle>(key)) {
        texture
    } else {
        let Some(image) = rasterize(name, pixels) else {
            return;
        };
        let texture = ctx.load_texture(
            format!("lucide-{name}-{pixels}"),
            image,
            TextureOptions::NEAREST,
        );
        ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
        texture
    };
    let edge = pixels as f32 / pixels_per_point;
    let min = Pos2::new(
        ((center.x - edge / 2.0) * pixels_per_point).round() / pixels_per_point,
        ((center.y - edge / 2.0) * pixels_per_point).round() / pixels_per_point,
    );
    painter.image(
        texture.id(),
        Rect::from_min_size(min, Vec2::splat(edge)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
}

pub const BATTERY_SIZE: f32 = 18.0;
const BATTERY_BOLT_SIZE: f32 = 12.0;
const BATTERY_BOLT_GAP: f32 = 2.0;

pub fn battery_leading_width(charging: bool) -> f32 {
    if charging {
        BATTERY_BOLT_SIZE + BATTERY_BOLT_GAP
    } else {
        0.0
    }
}

pub fn paint_battery(painter: &Painter, center: Pos2, level: f32, charging: bool, color: Color32) {
    let level = if level.is_finite() {
        level.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if level > 0.0 {
        let scale = BATTERY_SIZE / 24.0;
        let icon_min = center - Vec2::splat(BATTERY_SIZE / 2.0);
        let fill_min = icon_min + Vec2::new(4.5 * scale, 8.5 * scale);
        let fill_size = Vec2::new(11.0 * scale * level, 7.0 * scale);
        painter.rect_filled(
            Rect::from_min_size(fill_min, fill_size),
            1.2 * scale,
            Color32::WHITE,
        );
    }
    paint(
        painter,
        Glyph::Battery { charging: false },
        center,
        BATTERY_SIZE,
        color,
    );
    if charging {
        let bolt_center = center
            - Vec2::new(
                BATTERY_SIZE / 2.0 + BATTERY_BOLT_GAP + BATTERY_BOLT_SIZE / 2.0,
                0.0,
            );
        paint(
            painter,
            Glyph::BatteryBolt,
            bolt_center,
            BATTERY_BOLT_SIZE,
            color,
        );
    }
}
