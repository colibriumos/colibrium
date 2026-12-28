// Coordinates are measured in screen heights so the sun stays round.
type Color = [f32; 3];

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn noise(mut n: u32) -> f32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846ca68b);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32
}

fn ridge(x: f32, seed: u32) -> f32 {
    let mut height = 0.;
    for i in 0..8 {
        let p = (x + 10.) * (4 << i) as f32;
        let k = p as u32 + seed * 100000;
        height +=
            (noise(k) + (noise(k + 1) - noise(k)) * p.fract() - 0.5) * 0.14 * 0.54_f32.powi(i);
    }
    height
}

pub fn draw(width: usize, height: usize, stride: usize) -> Vec<u8> {
    let mut pixels = vec![0; height * stride];
    let scale = height as f32;
    let horizon = 0.68;
    let water = [34., 29., 79.];
    let ranges = [
        [167., 76., 126.],
        [101., 54., 116.],
        [53., 35., 91.],
        [24., 21., 58.],
    ];
    for col in 0..width {
        let x = (col as f32 + 0.5 - width as f32 / 2.) / scale;
        let slopes: [f32; 4] = std::array::from_fn(|i| {
            0.58 + i as f32 * 0.081 - x.abs() * (0.19 + 0.07 * i as f32) + ridge(x, i as u32 + 1)
        });
        for y in 0..height {
            let v = (y as f32 + 0.5) / scale;
            let d = (x * x + (v - 0.46).powi(2)).sqrt();
            let grain = noise((y * width + col) as u32);
            let mut color = if v < horizon {
                let sky = mix([16., 15., 53.], [111., 55., 137.], v / 0.39);
                let sky = mix(sky, [255., 117., 105.], (v - 0.28) / 0.30);
                let sky = mix(sky, [255., 175., 112.], (v - 0.58) / 0.1);
                let glow = (1. - d / 0.58).max(0.).powi(2);
                let sky = mix(sky, [255., 128., 78.], glow);
                let sun = mix([255., 246., 173.], [255., 147., 83.], (v - 0.32) / 0.29);
                mix(sky, sun, (0.15 - d) * scale + 0.5)
            } else {
                let depth = (v - horizon) / (1. - horizon);
                let line = (depth.sqrt() * 150.) as u32;
                let ripple = noise(line) - 0.5;
                let offset = x + ripple * (0.035 + depth * 0.35);
                let shine = (1. - offset.abs() / (0.12 + 0.15 * depth)).max(0.);
                let lake = mix([213., 92., 134.], water, depth.sqrt() + ripple * 0.08);
                mix(
                    lake,
                    [255., 200., 117.],
                    shine * (1. - depth) * (0.65 + ripple),
                )
            };
            for (i, slope) in slopes.iter().enumerate() {
                let shoreline = horizon + i as f32 * 0.022;
                if *slope < shoreline && v >= *slope && v < shoreline {
                    color = ranges[i];
                }
            }
            let idx = y * stride + col * 4;
            for c in 0..3 {
                pixels[idx + c] = (color[2 - c] + grain * 2.0 - 0.5) as u8;
            }
        }
    }
    // A sparse scattering of stars above the peaks.
    for n in 0..90 {
        let x = (noise(n + 10) * width as f32) as usize;
        let y = (noise(n + 310) * scale * 0.26) as usize;
        let radius = (scale * (0.0005 + noise(n + 210) * 0.001)).max(1.);
        let r = radius.ceil() as usize;
        for row in y.saturating_sub(r)..(y + r + 1).min(height) {
            for col in x.saturating_sub(r)..(x + r + 1).min(width) {
                let distance = (col.abs_diff(x) as f32).hypot(row.abs_diff(y) as f32);
                let alpha = (1. - distance / radius).max(0.) * (0.2 + noise(n + 400) * 0.65);
                let start = row * stride + col * 4;
                for channel in &mut pixels[start..start + 3] {
                    *channel = (*channel as f32 * (1. - alpha) + 255. * alpha) as u8;
                }
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_with_row_padding() {
        let frame = draw(160, 90, 672);
        assert_eq!(frame.len(), 90 * 672);
        for row in frame.as_chunks::<672>().0 {
            assert!(row[640..].iter().all(|byte| *byte == 0));
        }
        let center = 41 * 672 + 80 * 4;
        assert!(frame[center + 2] > 240);
        assert!(frame[2] < 40);
    }
}
