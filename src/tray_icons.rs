use ksni::Icon;

/// Generates a glossy Android-style Emerald Green Glowing Privacy Dot (32x32 ARGB32)
pub fn generate_green_privacy_dot_icon() -> Icon {
    let size = 32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let center_x = 16.0f32;
    let center_y = 16.0f32;
    let radius = 9.0f32;
    let glow_radius = 14.5f32;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - center_x;
            let dy = y as f32 + 0.5 - center_y;
            let dist = (dx * dx + dy * dy).sqrt();

            if dist <= radius {
                // Core dot with radial highlight (liquid-glass effect)
                let hl_dx = x as f32 + 0.5 - 13.5;
                let hl_dy = y as f32 + 0.5 - 13.5;
                let hl_dist = (hl_dx * hl_dx + hl_dy * hl_dy).sqrt();
                let factor = (1.0 - (hl_dist / radius).min(1.0)).max(0.0);

                let r = (0.0 + factor * 80.0) as u8;
                let g = (230.0 + factor * 25.0).min(255.0) as u8;
                let b = (118.0 + factor * 80.0).min(255.0) as u8;
                let a = 255u8;

                // Network byte order ARGB32: A, R, G, B
                data.push(a);
                data.push(r);
                data.push(g);
                data.push(b);
            } else if dist <= glow_radius {
                // Soft outer glowing halo
                let glow_factor = 1.0 - (dist - radius) / (glow_radius - radius);
                let alpha = (glow_factor * glow_factor * 180.0) as u8;
                let r = 0u8;
                let g = 230u8;
                let b = 118u8;

                data.push(alpha);
                data.push(r);
                data.push(g);
                data.push(b);
            } else {
                // Transparent background
                data.push(0);
                data.push(0);
                data.push(0);
                data.push(0);
            }
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}

/// Generates a Glowing Amber/Red Warning/Blocked Dot (32x32 ARGB32)
#[allow(dead_code)]
pub fn generate_red_blocked_icon() -> Icon {
    let size = 32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let center_x = 16.0f32;
    let center_y = 16.0f32;
    let radius = 9.0f32;
    let glow_radius = 14.5f32;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - center_x;
            let dy = y as f32 + 0.5 - center_y;
            let dist = (dx * dx + dy * dy).sqrt();

            if dist <= radius {
                let hl_dx = x as f32 + 0.5 - 13.5;
                let hl_dy = y as f32 + 0.5 - 13.5;
                let hl_dist = (hl_dx * hl_dx + hl_dy * hl_dy).sqrt();
                let factor = (1.0 - (hl_dist / radius).min(1.0)).max(0.0);

                let r = (235.0 + factor * 20.0).min(255.0) as u8;
                let g = (23.0 + factor * 40.0) as u8;
                let b = (68.0 + factor * 40.0) as u8;
                let a = 255u8;

                data.push(a);
                data.push(r);
                data.push(g);
                data.push(b);
            } else if dist <= glow_radius {
                let glow_factor = 1.0 - (dist - radius) / (glow_radius - radius);
                let alpha = (glow_factor * glow_factor * 180.0) as u8;
                let r = 255u8;
                let g = 23u8;
                let b = 68u8;

                data.push(alpha);
                data.push(r);
                data.push(g);
                data.push(b);
            } else {
                data.push(0);
                data.push(0);
                data.push(0);
                data.push(0);
            }
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}

/// Generates a Sleek Standby Privacy Shield Icon (32x32 ARGB32)
pub fn generate_shield_icon() -> Icon {
    let size = 32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);

    for y in 0..size {
        for x in 0..size {
            let px = x as f32;
            let py = y as f32;

            // Shield shape bounding formula
            let within_shield = py >= 6.0 && py <= 27.0 && {
                let half_width = if py <= 16.0 {
                    10.0
                } else {
                    10.0 * (1.0 - ((py - 16.0) / 11.0).powi(2)).max(0.0).sqrt()
                };
                px >= (16.0 - half_width) && px <= (16.0 + half_width)
            };

            let is_border = within_shield && {
                let edge_dist = ((px - 16.0).abs()).max((py - 16.0).abs());
                edge_dist >= 8.5 || py <= 7.5 || py >= 25.5
            };

            // Small subtle center padlock/dot indicator
            let is_center_dot = {
                let dx = px - 16.0;
                let dy = py - 16.0;
                (dx * dx + dy * dy) <= 8.0
            };

            if is_border {
                // Crisp steel silver border
                data.push(240); // A
                data.push(160); // R
                data.push(175); // G
                data.push(190); // B
            } else if is_center_dot {
                // Subtle emerald green center lock
                data.push(255);
                data.push(0);
                data.push(230);
                data.push(118);
            } else if within_shield {
                // Dark translucent liquid-glass body (#10141d)
                data.push(200);
                data.push(16);
                data.push(20);
                data.push(29);
            } else {
                // Fully transparent
                data.push(0);
                data.push(0);
                data.push(0);
                data.push(0);
            }
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}
