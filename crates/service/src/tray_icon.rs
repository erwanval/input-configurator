//! The tray icon's pictures, drawn here as ARGB32 pixmaps (StatusNotifierItem `IconPixmap`), so
//! they need no icon theme and no installed file: the mockup v4 glyph (two keys joined by
//! lines) and a badge per state (`SPEC.md` §7.10). A placeholder until the visual design pass
//! (ROADMAP M6). Shapes are signed distances on a 24-unit grid, anti-aliased by coverage.

/// The tray icon's state (`SPEC.md` §7.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconState {
    Normal,
    Paused,
    /// A macro recording runs.
    Recording,
    /// A file can't be read, or device access is missing.
    Error,
}

/// Sizes the host picks from.
const SIZES: [u32; 6] = [16, 22, 24, 32, 48, 64];

type Rgba = [f32; 4];

/// The glyph: light, with a dark halo so it reads on light and dark panels.
const GLYPH: Rgba = [0.91, 0.93, 0.96, 1.0];
const HALO: Rgba = [0.08, 0.09, 0.12, 0.6];
const BLUE: Rgba = [0.24, 0.50, 0.88, 1.0];
const RED: Rgba = [0.90, 0.22, 0.21, 1.0];
const AMBER: Rgba = [0.95, 0.69, 0.29, 1.0];
const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];
const DARK: Rgba = [0.23, 0.16, 0.0, 1.0];

/// Every size of the state's picture.
pub fn pixmaps(state: IconState) -> Vec<ksni::Icon> {
    SIZES
        .iter()
        .map(|&size| ksni::Icon {
            width: size as i32,
            height: size as i32,
            data: draw(state, size),
        })
        .collect()
}

/// One picture: `size`² pixels, ARGB32 in network byte order, not premultiplied.
pub fn draw(state: IconState, size: u32) -> Vec<u8> {
    let scale = size as f32 / 24.0;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let c = pixel(state, p, scale);
            let a = c[3].clamp(0.0, 1.0);
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let un = |v: f32| if a > 0.0 { v / a } else { 0.0 };
            out.extend([byte(a), byte(un(c[0])), byte(un(c[1])), byte(un(c[2]))]);
        }
    }
    out
}

/// The premultiplied colour at `p` (grid units); `scale` is pixels per unit.
fn pixel(state: IconState, p: (f32, f32), scale: f32) -> Rgba {
    let cover = |d: f32| (0.5 - d * scale).clamp(0.0, 1.0);
    let mut c = [0.0f32; 4];
    let over = |c: &mut Rgba, col: Rgba, k: f32| {
        let a = col[3] * k;
        for i in 0..3 {
            c[i] = col[i] * a + c[i] * (1.0 - a);
        }
        c[3] = a + c[3] * (1.0 - a);
    };
    let glyph = glyph(p);
    over(&mut c, HALO, cover(glyph - 0.9));
    over(&mut c, GLYPH, cover(glyph - 0.1));
    if state == IconState::Normal {
        return c;
    }
    // The badge's cut-out, so it stands apart from the glyph.
    let gap = cover(circle(p, (18.0, 18.0), 7.4));
    for v in &mut c {
        *v *= 1.0 - gap;
    }
    match state {
        IconState::Paused => {
            over(
                &mut c,
                BLUE,
                cover(rounded_box(p, (18.0, 18.0), (5.5, 5.5), 1.5)),
            );
            for x in [16.3, 19.7] {
                over(
                    &mut c,
                    WHITE,
                    cover(rounded_box(p, (x, 18.0), (0.8, 2.8), 0.4)),
                );
            }
        }
        IconState::Recording => over(&mut c, RED, cover(circle(p, (18.0, 18.0), 5.2))),
        IconState::Error => {
            let tri = triangle(p, [(18.0, 11.8), (23.6, 23.0), (12.4, 23.0)]) - 0.4;
            over(&mut c, AMBER, cover(tri));
            over(
                &mut c,
                DARK,
                cover(segment(p, (18.0, 15.6), (18.0, 19.0)) - 0.8),
            );
            over(&mut c, DARK, cover(circle(p, (18.0, 21.2), 0.9)));
        }
        IconState::Normal => {}
    }
    c
}

/// The glyph's outline as a distance (stroke 1.8 units): mockup v4's tray icon.
fn glyph(p: (f32, f32)) -> f32 {
    let stroke = |d: f32| d.abs() - 0.9;
    [
        stroke(rounded_box(p, (7.0, 7.0), (4.0, 4.0), 2.0)),
        stroke(rounded_box(p, (17.0, 17.0), (4.0, 4.0), 2.0)),
        segment(p, (15.0, 7.0), (19.0, 7.0)) - 0.9,
        segment(p, (5.0, 17.0), (9.0, 17.0)) - 0.9,
    ]
    .into_iter()
    .fold(f32::MAX, f32::min)
}

fn circle(p: (f32, f32), c: (f32, f32), r: f32) -> f32 {
    (p.0 - c.0).hypot(p.1 - c.1) - r
}

fn rounded_box(p: (f32, f32), c: (f32, f32), half: (f32, f32), r: f32) -> f32 {
    let q = (
        (p.0 - c.0).abs() - half.0 + r,
        (p.1 - c.1).abs() - half.1 + r,
    );
    q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - r
}

fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (pa, ba) = ((p.0 - a.0, p.1 - a.1), (b.0 - a.0, b.1 - a.1));
    let h = ((pa.0 * ba.0 + pa.1 * ba.1) / (ba.0 * ba.0 + ba.1 * ba.1)).clamp(0.0, 1.0);
    (pa.0 - ba.0 * h).hypot(pa.1 - ba.1 * h)
}

/// A convex triangle, clockwise on screen: the largest distance to its edges' lines (exact
/// inside and near the edges, which is all the anti-aliasing needs).
fn triangle(p: (f32, f32), v: [(f32, f32); 3]) -> f32 {
    (0..3)
        .map(|i| {
            let (a, b) = (v[i], v[(i + 1) % 3]);
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let len = ex.hypot(ey);
            // The outward normal of a clockwise (on screen) edge.
            ((p.0 - a.0) * ey - (p.1 - a.1) * ex) / len
        })
        .fold(f32::MIN, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATES: [IconState; 4] = [
        IconState::Normal,
        IconState::Paused,
        IconState::Recording,
        IconState::Error,
    ];

    /// The pixel at grid point `p` of a 48-pixel picture: (alpha, red, green, blue).
    fn at(data: &[u8], p: (f32, f32)) -> [u8; 4] {
        let (x, y) = ((p.0 * 2.0) as usize, (p.1 * 2.0) as usize);
        let i = (y * 48 + x) * 4;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    #[test]
    fn every_size_and_state() {
        for s in STATES {
            let icons = pixmaps(s);
            assert_eq!(icons.len(), SIZES.len());
            for i in icons {
                assert_eq!(i.data.len(), (i.width * i.height * 4) as usize);
            }
        }
    }

    #[test]
    fn states_look_different_where_the_badge_is() {
        let pics: Vec<Vec<u8>> = STATES.iter().map(|&s| draw(s, 48)).collect();
        // The glyph's top-left key is the same in every state.
        for p in &pics {
            assert_eq!(at(p, (3.0, 7.0)), at(&pics[0], (3.0, 7.0)));
            assert!(at(p, (3.0, 7.0))[0] > 200);
        }
        // Inside each key: transparent.
        assert_eq!(at(&pics[0], (7.0, 7.0))[0], 0);
        let badge = |p: &[u8]| at(p, (18.0, 21.0));
        let [a, r, g, b] = badge(&pics[1]);
        assert!(a == 255 && b > r && b > g, "paused: blue");
        let [a, r, g, b] = badge(&pics[2]);
        assert!(a == 255 && r > 200 && g < 100 && b < 100, "recording: red");
        let [a, r, g, b] = at(&pics[3], (15.0, 21.5));
        assert!(a == 255 && r > 200 && g > 150 && b < 120, "error: amber");
        assert!(at(&pics[3], (18.0, 17.0))[1] < 100, "error: dark mark");
    }

    /// `IC_TRAY_ICONS=<folder> cargo test -p input-configurator-service tray_icon` writes each
    /// picture as a PAM file there, to look at.
    #[test]
    fn write_pictures_when_asked() {
        let Some(dir) = std::env::var_os("IC_TRAY_ICONS") else {
            return;
        };
        for s in STATES {
            for size in SIZES {
                let argb = draw(s, size);
                let mut pam = format!(
                    "P7\nWIDTH {size}\nHEIGHT {size}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
                )
                .into_bytes();
                for px in argb.chunks(4) {
                    pam.extend([px[1], px[2], px[3], px[0]]);
                }
                let path = std::path::Path::new(&dir).join(format!("{s:?}-{size}.pam"));
                std::fs::write(path, pam).expect("write");
            }
        }
    }
}
