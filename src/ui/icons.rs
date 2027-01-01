use egui::{Color32, Painter, Pos2, Stroke, Vec2};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy)]
pub enum Glyph {
    Battery { percent: f32, charging: bool },
    Speaker { percent: u8, muted: bool },
    Sun,
    Screenshot,
    Settings,
    Lock,
    Power,
    Wifi(u8),
    Bluetooth,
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
            "battery" => Self::Battery {
                percent: 100.0,
                charging: false,
            },
            "battery-charging" => Self::Battery {
                percent: 100.0,
                charging: true,
            },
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
            "bluetooth" => Self::Bluetooth,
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
}

struct Pen<'a> {
    painter: &'a Painter,
    center: Pos2,
    scale: f32,
    color: Color32,
}

impl Pen<'_> {
    fn point(&self, x: f32, y: f32) -> Pos2 {
        self.center + Vec2::new(x, y) * self.scale
    }

    fn snap(&self, value: f32) -> f32 {
        let pixels_per_point = self.painter.ctx().pixels_per_point();
        ((value * pixels_per_point - 0.5).round() + 0.5) / pixels_per_point
    }

    fn path(&self, points: &[(f32, f32)], color: Color32) {
        let positions: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(index, &(x, y))| {
                let mut point = self.point(x, y);
                let neighbors = [
                    index.checked_sub(1),
                    (index + 1 < points.len()).then_some(index + 1),
                ];
                if neighbors
                    .iter()
                    .flatten()
                    .any(|&other| (points[other].0 - x).abs() < 0.001)
                {
                    point.x = self.snap(point.x);
                }
                if neighbors
                    .iter()
                    .flatten()
                    .any(|&other| (points[other].1 - y).abs() < 0.001)
                {
                    point.y = self.snap(point.y);
                }
                point
            })
            .collect();
        self.painter.add(egui::Shape::line(
            positions.clone(),
            Stroke::new(1.35_f32, color),
        ));
        for point in positions {
            self.painter.circle_filled(point, 0.675, color);
        }
    }

    fn line(&self, a: (f32, f32), b: (f32, f32)) {
        self.path(&[a, b], self.color);
    }

    fn arc(&self, center: (f32, f32), radius: f32, start: f32, end: f32, color: Color32) {
        let arc_pixels =
            radius * self.scale * self.painter.ctx().pixels_per_point() * (end - start).abs();
        let steps = (arc_pixels / 1.5).ceil() as usize;
        let steps = steps.clamp(6, 20);
        let points: Vec<_> = (0..=steps)
            .map(|step| {
                let angle = start + (end - start) * step as f32 / steps as f32;
                (
                    center.0 + radius * angle.cos(),
                    center.1 + radius * angle.sin(),
                )
            })
            .collect();
        self.painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| self.point(x, y)).collect(),
            Stroke::new(1.35_f32, color),
        ));
        for &(x, y) in [points[0], *points.last().unwrap()].iter() {
            self.painter.circle_filled(self.point(x, y), 0.675, color);
        }
    }

    fn circle(&self, center: (f32, f32), radius: f32) {
        self.arc(center, radius, 0.0, TAU, self.color);
    }

    fn curve(&self, start: (f32, f32), control: (f32, f32), end: (f32, f32)) {
        let length = (control.0 - start.0).hypot(control.1 - start.1)
            + (end.0 - control.0).hypot(end.1 - control.1);
        let curve_pixels = length * self.scale * self.painter.ctx().pixels_per_point();
        let steps = ((curve_pixels / 1.5).ceil() as usize).clamp(6, 20);
        let points: Vec<_> = (0..=steps)
            .map(|step| {
                let t = step as f32 / steps as f32;
                let u = 1.0 - t;
                (
                    u * u * start.0 + 2.0 * u * t * control.0 + t * t * end.0,
                    u * u * start.1 + 2.0 * u * t * control.1 + t * t * end.1,
                )
            })
            .collect();
        self.painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| self.point(x, y)).collect(),
            Stroke::new(1.35_f32, self.color),
        ));
        for &(x, y) in [start, end].iter() {
            self.painter
                .circle_filled(self.point(x, y), 0.675, self.color);
        }
    }

    fn polygon(&self, points: &[(f32, f32)]) {
        let mut closed = points.to_vec();
        closed.push(points[0]);
        self.path(&closed, self.color);
    }
}

pub fn paint(painter: &Painter, glyph: Glyph, center: Pos2, size: f32, color: Color32) {
    let pen = Pen {
        painter,
        center,
        scale: size / 16.0,
        color,
    };
    match glyph {
        Glyph::Battery { percent, charging } => {
            let left = if charging { -2.5 } else { -6.5 };
            let body = [(left, -4.4), (5.5, -4.4), (5.5, 4.4), (left, 4.4)];
            pen.polygon(&body);
            pen.line((7.0, -1.7), (7.0, 1.7));
            let fill_width = (5.5 - left - 2.2) * (percent / 100.0).clamp(0.0, 1.0);
            if fill_width > 0.0 {
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        pen.point(left + 1.1, -3.0),
                        Vec2::new(fill_width * pen.scale, 6.0 * pen.scale),
                    ),
                    0.8,
                    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 66),
                );
            }
            if charging {
                pen.path(
                    &[(-5.0, -5.5), (-7.1, 0.0), (-4.8, 0.0), (-6.2, 5.5)],
                    color,
                );
            }
        }
        Glyph::Speaker { percent, muted } => {
            pen.polygon(&[
                (-7.2, -2.4),
                (-4.2, -2.4),
                (-0.8, -5.4),
                (-0.8, 5.4),
                (-4.2, 2.4),
                (-7.2, 2.4),
            ]);
            if muted || percent == 0 {
                pen.line((2.3, -3.0), (6.5, 3.0));
                pen.line((6.5, -3.0), (2.3, 3.0));
            } else {
                let level = percent.min(100) as f32 / 100.0 * 3.0;
                for (index, radius) in [2.7, 4.7, 6.7].into_iter().enumerate() {
                    let alpha = ((level - index as f32) * 1.8).clamp(0.08, 1.0);
                    let tint = Color32::from_rgba_unmultiplied(
                        color.r(),
                        color.g(),
                        color.b(),
                        (color.a() as f32 * alpha) as u8,
                    );
                    pen.arc((-0.7, 0.0), radius, -0.72, 0.72, tint);
                }
            }
        }
        Glyph::Sun => {
            pen.circle((0.0, 0.0), 2.9);
            for index in 0..8 {
                let angle = index as f32 * TAU / 8.0;
                let direction = (angle.cos(), angle.sin());
                pen.line(
                    (direction.0 * 5.1, direction.1 * 5.1),
                    (direction.0 * 7.1, direction.1 * 7.1),
                );
            }
        }
        Glyph::Screenshot => {
            for sx in [-1.0, 1.0] {
                for sy in [-1.0, 1.0] {
                    pen.path(
                        &[
                            (sx * 3.1, sy * 6.7),
                            (sx * 6.7, sy * 6.7),
                            (sx * 6.7, sy * 3.1),
                        ],
                        color,
                    );
                }
            }
            pen.circle((0.0, 0.0), 2.1);
        }
        Glyph::Settings => {
            pen.circle((0.0, 0.0), 5.1);
            pen.circle((0.0, 0.0), 1.8);
            for index in 0..8 {
                let angle = index as f32 * TAU / 8.0;
                let direction = (angle.cos(), angle.sin());
                pen.line(
                    (direction.0 * 5.1, direction.1 * 5.1),
                    (direction.0 * 7.0, direction.1 * 7.0),
                );
            }
        }
        Glyph::Lock => {
            pen.arc((0.0, -0.5), 3.7, PI, TAU, color);
            pen.line((-3.7, -0.5), (-3.7, 0.5));
            pen.line((3.7, -0.5), (3.7, 0.5));
            pen.polygon(&[(-5.3, 0.5), (5.3, 0.5), (5.3, 6.4), (-5.3, 6.4)]);
        }
        Glyph::Power => {
            pen.arc((0.0, 0.7), 5.9, -PI * 0.28, PI * 1.28, color);
            pen.line((0.0, -7.0), (0.0, -2.0));
        }
        Glyph::Wifi(signal) => {
            for (index, radius) in [2.0, 4.5, 7.0].into_iter().enumerate() {
                let threshold = [0, 25, 65][index];
                let tint = if signal >= threshold {
                    color
                } else {
                    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), color.a() / 4)
                };
                pen.arc((0.0, 4.9), radius, PI * 1.22, PI * 1.78, tint);
            }
            painter.circle_filled(pen.point(0.0, 4.9), 0.9, color);
        }
        Glyph::Bluetooth => {
            pen.path(&[(0.0, -7.0), (0.0, 7.0), (4.8, 2.8), (-4.6, -4.0)], color);
            pen.path(&[(-4.6, 4.0), (4.8, -2.8), (0.0, -7.0)], color);
        }
        Glyph::Gauge | Glyph::Performance | Glyph::PowerSaver => {
            pen.arc((0.0, 2.0), 6.5, PI, TAU, color);
            pen.line((-6.5, 2.0), (6.5, 2.0));
            let tip = match glyph {
                Glyph::Performance => (4.2, -2.6),
                Glyph::PowerSaver => (-4.2, -2.6),
                _ => (2.5, -3.1),
            };
            pen.line((0.0, 2.0), tip);
            painter.circle_filled(pen.point(0.0, 2.0), 0.9, color);
        }
        Glyph::NightLight | Glyph::DarkStyle => {
            pen.curve((1.8, -6.4), (-8.0, -0.5), (4.4, 5.2));
            pen.curve((4.4, 5.2), (-1.4, 2.2), (1.8, -6.4));
            if matches!(glyph, Glyph::NightLight) {
                pen.line((5.0, -6.4), (5.0, -3.8));
                pen.line((3.7, -5.1), (6.3, -5.1));
            }
        }
        Glyph::Keyboard => {
            pen.polygon(&[(-7.0, -4.8), (7.0, -4.8), (7.0, 4.8), (-7.0, 4.8)]);
            for x in [-4.5, -1.5, 1.5, 4.5] {
                painter.circle_filled(pen.point(x, -1.8), 0.55, color);
            }
            pen.line((-4.5, 2.1), (4.5, 2.1));
        }
        Glyph::Airplane => {
            pen.polygon(&[
                (0.0, -7.0),
                (1.3, -1.2),
                (6.9, 2.1),
                (6.9, 4.0),
                (1.2, 2.5),
                (1.2, 6.4),
                (-1.2, 6.4),
                (-1.2, 2.5),
                (-6.9, 4.0),
                (-6.9, 2.1),
                (-1.3, -1.2),
            ]);
        }
        Glyph::Rotate => {
            pen.arc((0.0, 0.0), 5.9, -PI * 0.2, PI * 0.9, color);
            pen.arc((0.0, 0.0), 5.9, PI * 0.8, PI * 1.9, color);
            pen.path(&[(5.8, -4.4), (6.6, -0.8), (3.0, -1.4)], color);
            pen.path(&[(-5.8, 4.4), (-6.6, 0.8), (-3.0, 1.4)], color);
        }
        Glyph::Chevron => pen.path(&[(-2.1, -4.0), (2.1, 0.0), (-2.1, 4.0)], color),
        Glyph::Check => pen.path(&[(-5.0, 0.0), (-1.2, 3.7), (5.4, -4.1)], color),
    }
}
