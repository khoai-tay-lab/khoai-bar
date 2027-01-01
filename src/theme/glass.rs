use super::palette::Palette;
use eframe::egui::{self, Color32, Painter, Rect, Shape, Stroke, StrokeKind};

/// Recolor egui's rounded tessellation, preserving its antialiased edge coverage.
fn gradient(painter: &Painter, rect: Rect, shape: Shape, colors: [Color32; 2]) {
    let shapes = vec![egui::epaint::ClippedShape {
        clip_rect: painter.clip_rect(),
        shape,
    }];
    for primitive in painter
        .ctx()
        .tessellate(shapes, painter.ctx().pixels_per_point())
    {
        if let egui::epaint::Primitive::Mesh(mut mesh) = primitive.primitive {
            for vertex in &mut mesh.vertices {
                let t = ((vertex.pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                let channels = std::array::from_fn::<_, 4, _>(|i| {
                    egui::lerp(colors[0][i] as f32..=colors[1][i] as f32, t).round() as u8
                });
                vertex.color = Color32::from_rgba_premultiplied(
                    channels[0],
                    channels[1],
                    channels[2],
                    channels[3],
                )
                .gamma_multiply(vertex.color.a() as f32 / 255.0);
            }
            painter.add(Shape::mesh(mesh));
        }
    }
}

pub fn fill(painter: &Painter, rect: Rect, radius: f32, palette: &Palette) {
    gradient(
        painter,
        rect,
        Shape::rect_filled(rect, radius, Color32::WHITE),
        palette.tint,
    );
}

pub fn rim(painter: &Painter, rect: Rect, radius: f32, width: f32, palette: &Palette) {
    if width > 0.0 {
        gradient(
            painter,
            rect,
            Shape::rect_stroke(
                rect,
                radius,
                Stroke::new(width, Color32::WHITE),
                StrokeKind::Inside,
            ),
            palette.rim,
        );
    }
}

pub fn shadow(painter: &Painter, rect: Rect, radius: f32) {
    // egui's blur approximates Smooth's wide falloff and tight contact shadow.
    for (blur, opacity) in [(34, 0.62), (7, 0.30)] {
        let shadow = egui::epaint::Shadow {
            offset: [0, 6],
            blur,
            spread: 0,
            color: Color32::from_black_alpha((255.0 * opacity) as u8),
        };
        painter.add(shadow.as_shape(rect, radius));
    }
}
