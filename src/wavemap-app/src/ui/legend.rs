//! Legend of the heatmap, painted inside the canvas (bottom-right), so a crop of the canvas
//! contains both the map and its legend (PNG export, spec F6.1).
//!
//! Content: numeric colour bar with ticks (dBm or Mbps) or the list of router colours, the
//! dead-zone hatching sample with its threshold, and the notes on the result (quality level,
//! "not up to date").

use std::sync::Arc;

use eframe::egui::{
    Color32, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId, Vec2,
};

use crate::results::{HATCH_TILE_PX, ResultView, Scale, format_value};
use crate::ui::colormap::color_at;

/// What the legend shows besides the notes.
#[derive(Debug, Clone, PartialEq)]
pub enum LegendBody {
    /// Colour bar of a numeric view.
    Gradient {
        /// Scale of the bar.
        scale: Scale,
        /// View (for the number format).
        view: ResultView,
    },
    /// One swatch per router.
    Routers(Vec<(String, Color32)>),
}

/// Everything the legend says.
#[derive(Debug, Clone, PartialEq)]
pub struct Legend {
    /// Title, with the unit.
    pub title: String,
    /// Bar or swatches.
    pub body: LegendBody,
    /// Text next to the hatching sample.
    pub dead_label: String,
    /// Extra lines; `true` marks a warning.
    pub notes: Vec<(String, bool)>,
}

const WIDTH: f32 = 240.0;
const PAD: f32 = 8.0;
const BAR_H: f32 = 14.0;
const SWATCH: f32 = 12.0;
const MARGIN: f32 = 10.0;

fn text(painter: &Painter, s: &str, size: f32, color: Color32, wrap: f32) -> Arc<Galley> {
    painter.layout(s.to_owned(), FontId::proportional(size), color, wrap)
}

/// Paints the legend in the bottom-right corner of `canvas`. Returns the rectangle used.
pub fn paint(painter: &Painter, canvas: Rect, legend: &Legend, hatch: TextureId) -> Rect {
    let fg = Color32::from_gray(25);
    let warn = Color32::from_rgb(170, 95, 0);
    let inner = WIDTH - 2.0 * PAD;
    let title = text(painter, &legend.title, 13.0, fg, inner);
    let dead = text(painter, &legend.dead_label, 12.0, fg, inner - SWATCH - 6.0);
    let notes: Vec<Arc<Galley>> = legend
        .notes
        .iter()
        .map(|(s, w)| text(painter, s, 11.5, if *w { warn } else { fg }, inner))
        .collect();
    let body_h = match &legend.body {
        LegendBody::Gradient { .. } => BAR_H + 4.0 + 14.0,
        LegendBody::Routers(list) => list.len() as f32 * (SWATCH + 4.0),
    };
    let height = PAD
        + title.size().y
        + 6.0
        + body_h
        + 6.0
        + dead.size().y.max(SWATCH)
        + notes.iter().map(|g| g.size().y + 3.0).sum::<f32>()
        + PAD;
    let rect = Rect::from_min_size(
        canvas.max - Vec2::new(WIDTH + MARGIN, height + MARGIN),
        Vec2::new(WIDTH, height),
    );
    painter.rect(
        rect,
        4.0,
        Color32::from_white_alpha(235),
        Stroke::new(1.0, Color32::from_gray(150)),
        StrokeKind::Inside,
    );

    let x0 = rect.min.x + PAD;
    let mut y = rect.min.y + PAD;
    let title_h = title.size().y;
    painter.galley(Pos2::new(x0, y), title, fg);
    y += title_h + 6.0;

    match &legend.body {
        LegendBody::Gradient { scale, view } => {
            let bar = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(inner, BAR_H));
            let mut mesh = Mesh::default();
            let steps = 64;
            for k in 0..steps {
                let a = k as f32 / steps as f32;
                let b = (k + 1) as f32 / steps as f32;
                let r = Rect::from_min_max(
                    Pos2::new(bar.min.x + a * bar.width(), bar.min.y),
                    Pos2::new(bar.min.x + b * bar.width(), bar.max.y),
                );
                mesh.add_colored_rect(r, color_at((a + b) / 2.0));
            }
            painter.add(Shape::mesh(mesh));
            painter.rect_stroke(bar, 0.0, Stroke::new(1.0, fg), StrokeKind::Inside);
            for v in scale.ticks() {
                let x = bar.min.x + scale.t(v) * bar.width();
                painter.line_segment(
                    [Pos2::new(x, bar.max.y), Pos2::new(x, bar.max.y + 4.0)],
                    Stroke::new(1.0, fg),
                );
                let label = text(painter, &format_value(*view, v), 11.0, fg, f32::INFINITY);
                let w = label.size().x;
                let lx = (x - w / 2.0).clamp(bar.min.x - 4.0, bar.max.x + 4.0 - w);
                painter.galley(Pos2::new(lx, bar.max.y + 4.0), label, fg);
            }
            y += body_h;
        }
        LegendBody::Routers(list) => {
            for (name, color) in list {
                let sw = Rect::from_min_size(Pos2::new(x0, y), Vec2::splat(SWATCH));
                painter.rect_filled(sw, 2.0, *color);
                let g = text(painter, name, 12.0, fg, inner - SWATCH - 6.0);
                painter.galley(Pos2::new(x0 + SWATCH + 6.0, y - 1.0), g, fg);
                y += SWATCH + 4.0;
            }
        }
    }
    y += 6.0;

    // Hatching sample on a mid colour of the scale, as on the map.
    let sw = Rect::from_min_size(Pos2::new(x0, y), Vec2::splat(SWATCH));
    painter.rect_filled(sw, 0.0, color_at(0.1));
    let mut mesh = Mesh::with_texture(hatch);
    let tile = HATCH_TILE_PX as f32;
    mesh.add_rect_with_uv(
        sw,
        Rect::from_min_max(
            (sw.min.to_vec2() / tile).to_pos2(),
            (sw.max.to_vec2() / tile).to_pos2(),
        ),
        Color32::WHITE,
    );
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(sw, 0.0, Stroke::new(1.0, fg), StrokeKind::Inside);
    let dead_h = dead.size().y;
    painter.galley(Pos2::new(x0 + SWATCH + 6.0, y - 1.0), dead, fg);
    y += dead_h.max(SWATCH);

    for g in notes {
        y += 3.0;
        let h = g.size().y;
        painter.galley(Pos2::new(x0, y), g, fg);
        y += h;
    }
    rect
}
