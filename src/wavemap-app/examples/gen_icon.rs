//! Generates the WaveMap RF application icon.
//!
//! Usage: `cargo run -p wavemap-app --release --example gen_icon -- <out-dir>`
//!
//! Writes `icon-1024.png` and an `icon.iconset/` folder (all the sizes macOS
//! `iconutil` expects) into `<out-dir>`. The drawing is procedural and deterministic: a
//! rounded-square body (superellipse, close to the macOS "continuous corner" shape) with a
//! transparent margin and a soft shadow, as in the macOS icon grid (824 px body on a 1024 px
//! canvas), holding a small floor plan, a signal heatmap and a router with Wi-Fi arcs.
//!
//! The committed assets live in `src/wavemap-app/assets/icon/`; `WaveMapRF.icns` is made from
//! the iconset with `iconutil -c icns icon.iconset -o WaveMapRF.icns` (macOS).

use std::error::Error;
use std::f64::consts::PI;
use std::fs;
use std::path::Path;

/// Canvas size of the master image (px).
const SIZE: usize = 1024;
/// Samples per pixel side (SS × SS supersampling).
const SS: usize = 4;
/// Body: centre and half side (824 px body on the 1024 px canvas).
const C: f64 = 512.0;
const HALF: f64 = 412.0;
/// Corners: superellipse of this radius and exponent, joined to straight sides. A corner-only
/// superellipse gives the flat sides and the gradual curvature of the macOS "continuous corner"
/// (a plain circle arc, exponent 2, shows a visible kink where it meets the side).
const CORNER_R: f64 = 290.0;
const CORNER_EXPONENT: f64 = 4.0;
/// Router position.
const ROUTER: (f64, f64) = (420.0, 615.0);

type Rgba = [f64; 4]; // premultiplied, 0..1
type Point = (f64, f64);
/// Wall as a segment between two points.
type Wall = (Point, Point);

fn hex(c: u32, a: f64) -> Rgba {
    let r = ((c >> 16) & 0xff) as f64 / 255.0;
    let g = ((c >> 8) & 0xff) as f64 / 255.0;
    let b = (c & 0xff) as f64 / 255.0;
    [r * a, g * a, b * a, a]
}

/// `top` over `bottom`, both premultiplied.
fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let k = 1.0 - top[3];
    [
        top[0] + bottom[0] * k,
        top[1] + bottom[1] * k,
        top[2] + bottom[2] * k,
        top[3] + bottom[3] * k,
    ]
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn rgb(c: u32) -> [f64; 3] {
    let p = hex(c, 1.0);
    [p[0], p[1], p[2]]
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Signal palette (same family as the app heatmap: purple → blue → teal → green → yellow).
fn palette(t: f64) -> [f64; 3] {
    const STOPS: [u32; 5] = [0x440154, 0x3B528B, 0x21918C, 0x5EC962, 0xFDE725];
    let t = t.clamp(0.0, 1.0) * 4.0;
    let i = (t.floor() as usize).min(3);
    mix(rgb(STOPS[i]), rgb(STOPS[i + 1]), t - i as f64)
}

fn inside_body(x: f64, y: f64) -> bool {
    let qx = (x - C).abs() - (HALF - CORNER_R);
    let qy = (y - C).abs() - (HALF - CORNER_R);
    if qx > CORNER_R || qy > CORNER_R {
        return false;
    }
    if qx <= 0.0 || qy <= 0.0 {
        return true;
    }
    (qx / CORNER_R).powf(CORNER_EXPONENT) + (qy / CORNER_R).powf(CORNER_EXPONENT) <= 1.0
}

/// Approximate signed distance to the body (rounded square, radius 200): used for the shadow.
fn body_distance(x: f64, y: f64) -> f64 {
    let r = 200.0;
    let qx = (x - C).abs() - (HALF - r);
    let qy = (y - C).abs() - (HALF - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

/// True on an arc of radius `r` around the router, between angles `a0..a1` (radians, y down),
/// with round caps.
fn on_arc(p: (f64, f64), r: f64, a0: f64, a1: f64, half_w: f64) -> bool {
    let (dx, dy) = (p.0 - ROUTER.0, p.1 - ROUTER.1);
    let d = (dx * dx + dy * dy).sqrt();
    let mut a = dy.atan2(dx);
    if a < 0.0 {
        a += 2.0 * PI;
    }
    if (a0..=a1).contains(&a) && (d - r).abs() <= half_w {
        return true;
    }
    [a0, a1].iter().any(|&e| {
        let end = (ROUTER.0 + r * e.cos(), ROUTER.1 + r * e.sin());
        ((p.0 - end.0).powi(2) + (p.1 - end.1).powi(2)).sqrt() <= half_w
    })
}

/// Floor plan: (outer walls, inner walls, window).
const LO: f64 = 236.0;
const HI: f64 = 788.0;
const MID_X: f64 = 620.0;
const MID_Y: f64 = 560.0;

fn walls() -> Vec<Wall> {
    vec![
        ((LO, LO), (HI, LO)),
        ((HI, LO), (HI, HI)),
        ((HI, HI), (500.0, HI)),
        ((380.0, HI), (LO, HI)),
        ((LO, HI), (LO, LO)),
        // Inner wall with a door to the top-right room.
        ((MID_X, LO), (MID_X, 380.0)),
        ((MID_X, 470.0), (MID_X, HI)),
        // Wall between the two right rooms, door near the corridor.
        ((690.0, MID_Y), (HI, MID_Y)),
    ]
}

/// Colour of one sample point.
fn sample(x: f64, y: f64, walls: &[Wall]) -> Rgba {
    if !inside_body(x, y) {
        return [0.0; 4];
    }
    // Background: deep blue vertical gradient with a faint top light.
    let t = ((y - (C - HALF)) / (2.0 * HALF)).clamp(0.0, 1.0);
    let bg = mix(rgb(0x163A66), rgb(0x0A1730), t);
    let mut px = [bg[0], bg[1], bg[2], 1.0];

    // Heatmap inside the plan, weaker behind the inner walls.
    if (LO..=HI).contains(&x) && (LO..=HI).contains(&y) {
        let d = ((x - ROUTER.0).powi(2) + (y - ROUTER.1).powi(2)).sqrt();
        let mut s = 1.0 - d / 620.0;
        if x > MID_X {
            s -= 0.12;
            if y > MID_Y {
                s -= 0.05;
            }
        }
        let c = palette(s);
        px = over([c[0] * 0.9, c[1] * 0.9, c[2] * 0.9, 0.9], px);
    }

    let p = (x, y);
    // Window on the bottom wall.
    if segment_distance(p, (380.0, HI), (500.0, HI)) <= 9.0 {
        px = over(hex(0x8FE3FF, 1.0), px);
    }
    // Walls.
    if walls
        .iter()
        .any(|&(a, b)| segment_distance(p, a, b) <= 15.0)
    {
        px = over(hex(0xF4F7FA, 1.0), px);
    }

    // Wi-Fi arcs above the router (angles around 270°, i.e. up on screen).
    let ink = 0x0B1E3A;
    for (r, alpha) in [(84.0, 1.0), (136.0, 0.92), (188.0, 0.8)] {
        if on_arc(p, r, 1.25 * PI, 1.75 * PI, 12.0) {
            px = over(hex(ink, alpha), px);
        }
    }
    // Router: dark disc with a white core.
    let dr = ((x - ROUTER.0).powi(2) + (y - ROUTER.1).powi(2)).sqrt();
    if dr <= 36.0 {
        px = over(hex(ink, 1.0), px);
    }
    if dr <= 15.0 {
        px = over(hex(0xFFFFFF, 1.0), px);
    }
    px
}

fn render() -> Vec<Rgba> {
    let walls = walls();
    let mut img = vec![[0.0; 4]; SIZE * SIZE];
    let step = 1.0 / SS as f64;
    for j in 0..SIZE {
        for i in 0..SIZE {
            let (x, y) = (i as f64 + 0.5, j as f64 + 0.5);
            // Soft shadow under the body, slightly lowered.
            let sd = body_distance(x, y - 12.0);
            let shadow = 0.32 * (1.0 - smoothstep(-8.0, 36.0, sd));
            let mut acc = [0.0; 4];
            for sj in 0..SS {
                for si in 0..SS {
                    let sx = i as f64 + (si as f64 + 0.5) * step;
                    let sy = j as f64 + (sj as f64 + 0.5) * step;
                    let s = sample(sx, sy, &walls);
                    for k in 0..4 {
                        acc[k] += s[k];
                    }
                }
            }
            let n = (SS * SS) as f64;
            let body = [acc[0] / n, acc[1] / n, acc[2] / n, acc[3] / n];
            img[j * SIZE + i] = over(body, [0.0, 0.0, 0.0, shadow]);
        }
    }
    img
}

/// Box-filter downscale of a premultiplied image by an integer factor.
fn downscale(img: &[Rgba], size: usize, factor: usize) -> Vec<Rgba> {
    let out_size = size / factor;
    let n = (factor * factor) as f64;
    let mut out = vec![[0.0; 4]; out_size * out_size];
    for j in 0..out_size {
        for i in 0..out_size {
            let mut acc = [0.0; 4];
            for dj in 0..factor {
                for di in 0..factor {
                    let s = img[(j * factor + dj) * size + i * factor + di];
                    for k in 0..4 {
                        acc[k] += s[k];
                    }
                }
            }
            out[j * out_size + i] = [acc[0] / n, acc[1] / n, acc[2] / n, acc[3] / n];
        }
    }
    out
}

fn write_png(path: &Path, img: &[Rgba], size: usize) -> Result<(), Box<dyn Error>> {
    let data: Vec<u8> = img
        .iter()
        .flat_map(|p| {
            let a = p[3];
            let un = |c: f64| {
                if a > 0.0 {
                    ((c / a).clamp(0.0, 1.0) * 255.0).round() as u8
                } else {
                    0
                }
            };
            [
                un(p[0]),
                un(p[1]),
                un(p[2]),
                (a.clamp(0.0, 1.0) * 255.0).round() as u8,
            ]
        })
        .collect();
    let file = fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size as u32, size as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let out = std::env::args().nth(1).ok_or("usage: gen_icon <out-dir>")?;
    let out = Path::new(&out);
    let set = out.join("icon.iconset");
    fs::create_dir_all(&set)?;

    let master = render();
    write_png(&out.join("icon-1024.png"), &master, SIZE)?;
    // Names required by `iconutil -c icns`.
    for (px, names) in [
        (16, &["icon_16x16.png"][..]),
        (32, &["icon_16x16@2x.png", "icon_32x32.png"][..]),
        (64, &["icon_32x32@2x.png"][..]),
        (128, &["icon_128x128.png"][..]),
        (256, &["icon_128x128@2x.png", "icon_256x256.png"][..]),
        (512, &["icon_256x256@2x.png", "icon_512x512.png"][..]),
        (1024, &["icon_512x512@2x.png"][..]),
    ] {
        let img = downscale(&master, SIZE, SIZE / px);
        for name in names {
            write_png(&set.join(name), &img, px)?;
        }
    }
    println!("icon written to {}", out.display());
    Ok(())
}
