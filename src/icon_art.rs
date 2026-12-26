//! The app mark, drawn in code: a core sample of four strata. Used for the
//! window, the notification area and the sidebar.

pub struct IconPixels {
    pub rgba: Vec<u8>,
    pub size: u32,
}

/// Layer colours from the surface down, and each layer's bottom edge (0–1).
pub const STRATA: [([u8; 3], f32); 4] = [
    ([0xF2, 0xC1, 0x6B], 0.24),
    ([0xE0, 0x8E, 0x3C], 0.46),
    ([0x2F, 0x8F, 0x8A], 0.74),
    ([0x1B, 0x4B, 0x5A], 1.0),
];

/// How far the layer boundary dips at horizontal position `x` (0–1).
pub fn boundary_offset(x: f32) -> f32 {
    0.05 * (x * std::f32::consts::TAU * 0.8 + 0.6).sin()
}

pub fn render(size: u32) -> IconPixels {
    const SAMPLES: u32 = 4;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let scale = 1.0 / (size * SAMPLES) as f32;
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u32; 3];
            let mut covered = 0u32;
            for sub in 0..SAMPLES * SAMPLES {
                let u = ((x * SAMPLES + sub % SAMPLES) as f32 + 0.5) * scale;
                let v = ((y * SAMPLES + sub / SAMPLES) as f32 + 0.5) * scale;
                if let Some(color) = color_at(u, v) {
                    covered += 1;
                    for (total, channel) in sum.iter_mut().zip(color) {
                        *total += u32::from(channel);
                    }
                }
            }
            let average = |total: u32| (total / covered.max(1)) as u8;
            let alpha = covered * 255 / (SAMPLES * SAMPLES);
            rgba.extend([average(sum[0]), average(sum[1]), average(sum[2]), alpha as u8]);
        }
    }
    IconPixels { rgba, size }
}

fn color_at(u: f32, v: f32) -> Option<[u8; 3]> {
    const MARGIN: f32 = 0.05;
    const RADIUS: f32 = 0.22;
    let half = 0.5 - MARGIN;
    let dx = ((u - 0.5).abs() - (half - RADIUS)).max(0.0);
    let dy = ((v - 0.5).abs() - (half - RADIUS)).max(0.0);
    if dx.hypot(dy) > RADIUS {
        return None;
    }
    let depth = (v - MARGIN) / (2.0 * half) + boundary_offset(u);
    STRATA
        .iter()
        .find(|(_, bottom)| depth <= *bottom)
        .or(STRATA.last())
        .map(|(color, _)| *color)
}
