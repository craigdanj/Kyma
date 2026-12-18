//! The app icon, drawn in code so the window and Dock can show it without an
//! image decoder: an octave of ivory and ebony keys under a gold arc (a grand
//! piano's lid seen from the side) on dark lacquer.

/// The icon as `n`×`n` straight-alpha RGBA.
pub fn rgba(n: u32) -> Vec<u8> {
    let k = 512.0 / n as f32; // icon units per pixel
    let cov = |d: f32| (0.5 - d / k).clamp(0.0, 1.0);
    let lerp = |a: [f32; 3], b: [f32; 3], t: f32| {
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
    };
    let over = |c: &mut [f32; 3], col: [f32; 3], a: f32| *c = lerp(*c, col, a);
    let rect = |x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        let (qx, qy) = (
            (x - cx).abs() - ((x1 - x0) * 0.5 - r),
            (y - cy).abs() - ((y1 - y0) * 0.5 - r),
        );
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    };
    let gold = [236.0, 196.0, 120.0];
    let ivory = [246.0, 240.0, 226.0];
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for py in 0..n {
        for px in 0..n {
            let (x, y) = ((px as f32 + 0.5) * k, (py as f32 + 0.5) * k);
            let sq = rect(x, y, 16.0, 16.0, 496.0, 496.0, 108.0);
            let mut c = lerp([40.0, 36.0, 34.0], [14.0, 13.0, 13.0], (y - 16.0) / 480.0);
            over(&mut c, [255.0; 3], 0.08 * cov((sq + 1.5).abs() - 1.0));
            // the lid: a gold arc
            let d = ((x - 256.0).hypot(y - 330.0) - 190.0).abs() - 7.0;
            if y < 300.0 {
                over(&mut c, gold, cov(d));
            }
            // seven white keys with shadows between
            let (top, bottom, left, w) = (230.0, 410.0, 106.0, 300.0 / 7.0);
            for i in 0..7 {
                let x0 = left + i as f32 * w;
                let d = rect(x, y, x0 + 2.5, top, x0 + w - 2.5, bottom, 6.0);
                let shade = 1.0 - 0.18 * ((y - top) / (bottom - top));
                over(&mut c, ivory.map(|v| v * shade), cov(d));
            }
            // five black keys
            for i in [0.0, 1.0, 3.0, 4.0, 5.0] {
                let cx = left + (i + 1.0) * w;
                let d = rect(x, y, cx - 12.0, top - 2.0, cx + 12.0, 334.0, 4.0);
                over(&mut c, lerp([30.0; 3], [8.0; 3], (y - top) / 100.0), cov(d));
            }
            out.extend_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, (cov(sq) * 255.0) as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn size_and_transparent_corners() {
        let px = super::rgba(64);
        assert_eq!(px.len(), 64 * 64 * 4);
        assert_eq!(px[3], 0, "corner outside the rounded square");
        assert_eq!(px[(32 * 64 + 32) * 4 + 3], 255, "centre is opaque");
    }
}
