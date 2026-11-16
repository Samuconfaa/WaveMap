//! Export of a result: PNG of the current view (screenshot of the canvas, which contains the
//! legend), simple PNG computed on the CPU (fallback: map and colour bar, no text) and JSON.
//!
//! The screenshot path is preferred because it shows exactly what the user sees, legend text
//! included, without a text renderer of our own (decision D10). The CPU path does not depend on
//! the graphics backend and is the one covered by the automated test (T60).

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{Color32, ColorImage, Rect};
use serde_json::{Value, json};
use wavemap_core::{Band, Project};
use wavemap_sim::NO_ROUTER;
use wavemap_sim::deadzone::dead_zone_mask;

use crate::jobs::Finished;
use crate::results::{HATCH_TILE_PX, ResultView, Scale, ScaleMode};
use crate::ui::colormap::color_at;

/// Long side of the simple PNG map, in pixels (cells are scaled by a whole factor).
pub const SIMPLE_TARGET_PX: usize = 1024;
/// Largest scale factor of a cell in the simple PNG.
const MAX_CELL_PX: usize = 32;
/// Space between map and colour bar, and around the bar.
pub const BAR_GAP_PX: usize = 16;
/// Height of the colour bar in the simple PNG.
pub const BAR_H_PX: usize = 24;

/// Encodes an image as an 8-bit RGBA PNG.
pub fn encode_png(img: &ColorImage) -> Result<Vec<u8>, String> {
    let [w, h] = img.size;
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        let data: Vec<u8> = img
            .pixels
            .iter()
            .flat_map(|c| c.to_srgba_unmultiplied())
            .collect();
        writer.write_image_data(&data).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Writes `img` as PNG to `path`.
pub fn write_png(path: &Path, img: &ColorImage) -> Result<(), String> {
    let bytes = encode_png(img)?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

/// Scale factor of a cell in the simple PNG.
pub fn cell_px(cols: usize, rows: usize) -> usize {
    let long = cols.max(rows).max(1);
    (SIMPLE_TARGET_PX / long).clamp(1, MAX_CELL_PX)
}

/// Simple PNG: `heat` (one pixel per cell, top row first) scaled up, dead cells hatched, and
/// for numeric views a colour bar underneath. White background, no text.
pub fn simple_image(heat: &ColorImage, dead_top_first: &[bool], bar: Option<&Scale>) -> ColorImage {
    let [cols, rows] = heat.size;
    let k = cell_px(cols, rows);
    let (w, map_h) = (cols * k, rows * k);
    let h = if bar.is_some() {
        map_h + 2 * BAR_GAP_PX + BAR_H_PX
    } else {
        map_h
    };
    let mut pixels = vec![Color32::WHITE; w * h];
    for y in 0..map_h {
        for x in 0..w {
            let i = (y / k) * cols + x / k;
            let hatch =
                dead_top_first.get(i).copied().unwrap_or(false) && (x + y) % HATCH_TILE_PX == 0;
            pixels[y * w + x] = if hatch {
                Color32::WHITE
            } else {
                heat.pixels[i]
            };
        }
    }
    if bar.is_some() {
        let top = map_h + BAR_GAP_PX;
        let inner = w.saturating_sub(2 * BAR_GAP_PX).max(1);
        for y in top..top + BAR_H_PX {
            for x in 0..w {
                if x < BAR_GAP_PX || x >= BAR_GAP_PX + inner {
                    continue;
                }
                let t = (x - BAR_GAP_PX) as f32 / (inner - 1).max(1) as f32;
                pixels[y * w + x] = color_at(t);
            }
        }
    }
    ColorImage::new([w, h], pixels)
}

/// Dead-zone mask in image order (top row first), as [`simple_image`] wants it.
pub fn dead_top_first(f: &Finished, threshold_dbm: f64) -> Vec<bool> {
    let r = &f.result;
    let mask = dead_zone_mask(r, threshold_dbm);
    let mut out = Vec::with_capacity(mask.len());
    for row in (0..r.rows).rev() {
        for col in 0..r.cols {
            out.push(mask[r.index(col, row)]);
        }
    }
    out
}

/// Simple PNG of the current view of `f`.
pub fn simple_png_of(
    f: &mut Finished,
    project: &Project,
    view: ResultView,
    mode: ScaleMode,
) -> ColorImage {
    let heat = f.image(project, view, mode);
    let dead = dead_top_first(f, project.settings.dead_zone_threshold_dbm);
    let scale = f.scale(project, view, mode);
    let bar = (view != ResultView::Router).then_some(&scale);
    simple_image(&heat, &dead, bar)
}

fn round2(v: f32) -> Value {
    json!((f64::from(v) * 100.0).round() / 100.0)
}

/// JSON of a result (format `wavemap-result` v1, `docs/api-notes.md` section 5).
pub fn result_json(f: &mut Finished, project: &Project) -> Value {
    let mbps = f.mbps(project);
    let r = &f.result;
    let band = match r.band {
        Band::Ghz2_4 => "ghz_2_4",
        Band::Ghz5 => "ghz_5",
    };
    let routers: Vec<Value> = f
        .router_ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let name = project.router(*id).map(|x| x.name.clone());
            json!({"index": i, "id": id.0, "name": name})
        })
        .collect();
    let served = |i: usize| r.best_router[i] != NO_ROUTER;
    let power: Vec<Value> = (0..r.power_dbm.len())
        .map(|i| {
            if served(i) {
                round2(r.power_dbm[i])
            } else {
                Value::Null
            }
        })
        .collect();
    let best: Vec<Value> = r
        .best_router
        .iter()
        .map(|&b| {
            if b == NO_ROUTER {
                Value::Null
            } else {
                json!(b)
            }
        })
        .collect();
    let q = &f.quality;
    json!({
        "format": "wavemap-result",
        "format_version": 1,
        "app_version": env!("CARGO_PKG_VERSION"),
        "project": project.name,
        "floor": {
            "id": r.floor.0,
            "name": project.floor(r.floor).map(|x| x.name.clone()),
        },
        "band": band,
        "grid": {
            "origin_m": [r.origin.x, r.origin.y],
            "cell_m": r.cell_m,
            "cols": r.cols,
            "rows": r.rows,
            "row_order": "bottom_to_top",
        },
        "quality": {
            "level": q.level.index(),
            "reflection_order": q.used.reflection_order,
            "diffraction_order": q.used.diffraction_order,
            "grid_m": q.used.grid_m,
            "restarts": q.restarts,
            "elapsed_s": q.elapsed_s,
            "over_budget": q.over_budget,
        },
        "stale": f.is_stale(),
        "dead_zone_threshold_dbm": project.settings.dead_zone_threshold_dbm,
        "sensitivity_dbm": project.settings.sensitivity_dbm,
        "routers": routers,
        "power_dbm": power,
        "throughput_mbps": mbps.iter().map(|&m| round2(m)).collect::<Vec<_>>(),
        "best_router": best,
        "accuracy_note": "Approximate model: typical error 5-10 dB before calibration. \
                          Throughput is a theoretical maximum for a generic client.",
    })
}

/// A PNG screenshot waiting for the next frame's pixels.
pub struct PendingShot {
    /// Destination file.
    pub path: std::path::PathBuf,
    /// Area to keep, in points.
    pub rect: Rect,
    /// Points to pixels at the time of the request.
    pub pixels_per_point: f32,
    /// Where the integration sends the pixels.
    pub rx: Receiver<Arc<ColorImage>>,
    /// Frames waited so far.
    pub frames: u32,
}

/// Frames to wait for a screenshot before using the CPU export.
pub const SHOT_TIMEOUT_FRAMES: u32 = 30;

/// Outcome of a poll of a pending screenshot.
pub enum ShotPoll {
    /// Not yet.
    Waiting,
    /// The cropped image is ready.
    Ready(ColorImage),
    /// No pixels came (backend without screenshots): use the CPU export.
    Unavailable,
}

impl PendingShot {
    /// Checks for the pixels; crops them to the canvas.
    pub fn poll(&mut self) -> ShotPoll {
        match self.rx.try_recv() {
            Ok(img) => ShotPoll::Ready(img.region(&self.rect, Some(self.pixels_per_point))),
            Err(TryRecvError::Disconnected) => ShotPoll::Unavailable,
            Err(TryRecvError::Empty) => {
                self.frames += 1;
                if self.frames > SHOT_TIMEOUT_FRAMES {
                    ShotPoll::Unavailable
                } else {
                    ShotPoll::Waiting
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::SimRunner;
    use crate::results::heat_image;
    use crate::state::AppState;
    use wavemap_core::fixtures::apartment_2br;

    fn finished(state: &AppState, band: Band) -> SimRunner {
        let mut runner = SimRunner::default();
        runner.start(state, band).expect("starts");
        let t0 = std::time::Instant::now();
        while runner.is_running() {
            assert!(runner.poll().is_none());
            assert!(t0.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        runner
    }

    fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = dec.read_info().expect("valid PNG header");
        let mut buf = vec![0; reader.output_buffer_size().expect("size")];
        let info = reader.next_frame(&mut buf).expect("valid PNG data");
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    /// T60 (automated part): the simple PNG is a valid file with the map and the colour bar,
    /// and its size follows from the grid.
    #[test]
    fn t60_simple_png_is_valid_with_map_and_bar() {
        let state = AppState::new(apartment_2br());
        let mut runner = finished(&state, Band::Ghz5);
        let f = runner.result_mut(state.floor, Band::Ghz5).expect("result");
        let (cols, rows) = (f.result.cols, f.result.rows);
        let img = simple_png_of(f, &state.project, ResultView::Power, ScaleMode::Fixed);
        let k = cell_px(cols, rows);
        assert_eq!(img.size, [cols * k, rows * k + 2 * BAR_GAP_PX + BAR_H_PX]);
        let (w, h, data) = decode(&encode_png(&img).expect("encoded"));
        assert_eq!((w as usize, h as usize), (img.size[0], img.size[1]));
        assert_eq!(data.len(), img.size[0] * img.size[1] * 4);
        // The bar runs from the lowest to the highest colour of the scale.
        let row = rows * k + BAR_GAP_PX + BAR_H_PX / 2;
        let px = |x: usize| {
            let o = (row * img.size[0] + x) * 4;
            Color32::from_rgb(data[o], data[o + 1], data[o + 2])
        };
        assert_eq!(px(BAR_GAP_PX), color_at(0.0));
        assert_eq!(px(img.size[0] - BAR_GAP_PX - 1), color_at(1.0));
        // The map is not blank.
        let distinct: std::collections::HashSet<_> =
            img.pixels[..cols * k * rows * k].iter().collect();
        assert!(distinct.len() > 10);

        // The router view has no bar.
        let routers = simple_png_of(f, &state.project, ResultView::Router, ScaleMode::Fixed);
        assert_eq!(routers.size, [cols * k, rows * k]);
    }

    /// T70 (automated part): the simple PNG uses the scale chosen on screen.
    #[test]
    fn t70_simple_png_follows_the_scale_mode() {
        let state = AppState::new(apartment_2br());
        let mut runner = finished(&state, Band::Ghz2_4);
        let f = runner
            .result_mut(state.floor, Band::Ghz2_4)
            .expect("result");
        let fixed = simple_png_of(f, &state.project, ResultView::Power, ScaleMode::Fixed);
        let fitted = simple_png_of(f, &state.project, ResultView::Power, ScaleMode::Fitted);
        assert_eq!(fixed.size, fitted.size);
        let heat_px = fixed.size[0] * (fixed.size[1] - 2 * BAR_GAP_PX - BAR_H_PX);
        assert_ne!(fixed.pixels[..heat_px], fitted.pixels[..heat_px]);
        let screen = f.image(&state.project, ResultView::Power, ScaleMode::Fitted);
        let mbps = f.mbps(&state.project);
        let scale = f.scale(&state.project, ResultView::Power, ScaleMode::Fitted);
        let on_screen = heat_image(&f.result, ResultView::Power, &mbps, &scale);
        assert_eq!(screen.pixels, on_screen.pixels);
    }

    #[test]
    fn dead_cells_are_hatched_in_the_simple_png() {
        let heat = ColorImage::new([2, 1], vec![Color32::RED, Color32::RED]);
        let img = simple_image(&heat, &[true, false], None);
        let k = cell_px(2, 1);
        let w = img.size[0];
        let white_left = (0..k).filter(|&x| img.pixels[x] == Color32::WHITE).count();
        let white_right = (k..2 * k)
            .filter(|&x| img.pixels[x] == Color32::WHITE)
            .count();
        assert!(white_left > 0, "hatch lines on the dead cell");
        assert_eq!(white_right, 0, "no hatch on the live cell");
        assert_eq!(w, 2 * k);
    }

    #[test]
    fn result_json_has_grid_values_and_routers() {
        let state = AppState::new(apartment_2br());
        let mut runner = finished(&state, Band::Ghz2_4);
        let f = runner
            .result_mut(state.floor, Band::Ghz2_4)
            .expect("result");
        let n = f.result.cols * f.result.rows;
        let v = result_json(f, &state.project);
        assert_eq!(v["format"], "wavemap-result");
        assert_eq!(v["band"], "ghz_2_4");
        assert_eq!(v["power_dbm"].as_array().expect("array").len(), n);
        assert_eq!(v["throughput_mbps"].as_array().expect("array").len(), n);
        assert_eq!(
            v["routers"][0]["name"],
            state.project.routers[0].name.as_str()
        );
        assert_eq!(v["grid"]["row_order"], "bottom_to_top");
        assert_eq!(v["stale"], false);
    }

    #[test]
    fn crop_keeps_the_canvas_area_in_pixels() {
        let (rx, tx) = {
            let (tx, rx) = std::sync::mpsc::channel();
            (rx, tx)
        };
        let full = ColorImage::new([200, 100], vec![Color32::BLUE; 200 * 100]);
        tx.send(Arc::new(full)).expect("send");
        let mut shot = PendingShot {
            path: "x.png".into(),
            rect: Rect::from_min_size([10.0, 5.0].into(), [40.0, 20.0].into()),
            pixels_per_point: 2.0,
            rx,
            frames: 0,
        };
        match shot.poll() {
            ShotPoll::Ready(img) => assert_eq!(img.size, [80, 40]),
            _ => panic!("expected the image"),
        }
        drop(tx);
        assert!(matches!(shot.poll(), ShotPoll::Unavailable));
    }
}
