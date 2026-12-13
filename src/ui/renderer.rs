use crate::bt::{DeviceKind, WirelessDevice};

/// RGBA color in straight alpha (0..=255)
#[derive(Clone, Copy)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_alpha(self, alpha_scale: f32) -> Self {
        let a = ((self.a as f32) * alpha_scale.clamp(0.0, 1.0)).round() as u8;
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }
}

/// 32-bit Premultiplied BGRA Canvas for Win32 UpdateLayeredWindow
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Self {
        Self::new_scaled(width, height, 1.0)
    }

    /// Creates a physical pixel buffer for a logical canvas scaled by `scale`, so all SDF vector
    /// primitives stay razor-sharp at any resolution or DPI.
    pub fn new_scaled(logical_w: i32, logical_h: i32, scale: f32) -> Self {
        let s = scale.clamp(0.5, 4.0);
        let width = ((logical_w as f32) * s).round().max(1.0) as i32;
        let height = ((logical_h as f32) * s).round().max(1.0) as i32;
        Self {
            width,
            height,
            scale: s,
            pixels: vec![0u32; (width * height) as usize],
        }
    }

    #[inline]
    pub fn apply_opacity(&mut self, opacity: f32) {
        let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
        if a >= 255 {
            return;
        }
        if a == 0 {
            self.pixels.fill(0);
            return;
        }
        for px in &mut self.pixels {
            let p = *px;
            if p == 0 {
                continue;
            }
            let pa = (((p >> 24) & 0xFF) * a + 127) / 255;
            let pr = (((p >> 16) & 0xFF) * a + 127) / 255;
            let pg = (((p >> 8) & 0xFF) * a + 127) / 255;
            let pb = ((p & 0xFF) * a + 127) / 255;
            *px = (pa << 24) | (pr << 16) | (pg << 8) | pb;
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Rgba) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || color.a == 0 {
            return;
        }
        let idx = (y * self.width + x) as usize;
        let dst = self.pixels[idx];

        let sa = color.a as u32;
        let sr = (color.r as u32 * sa + 127) / 255;
        let sg = (color.g as u32 * sa + 127) / 255;
        let sb = (color.b as u32 * sa + 127) / 255;

        let da = (dst >> 24) & 0xFF;
        let dr = (dst >> 16) & 0xFF;
        let dg = (dst >> 8) & 0xFF;
        let db = dst & 0xFF;

        let inv_sa = 255 - sa;
        let out_a = sa + (da * inv_sa + 127) / 255;
        let out_r = sr + (dr * inv_sa + 127) / 255;
        let out_g = sg + (dg * inv_sa + 127) / 255;
        let out_b = sb + (db * inv_sa + 127) / 255;

        self.pixels[idx] = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
    }

    /// Anti-aliased SDF rounded rectangle fill + optional border
    pub fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: Rgba,
        border: Option<(f32, Rgba)>,
    ) {
        let s = self.scale;
        let (x, y, w, h, radius) = (x * s, y * s, w * s, h * s, radius * s);
        let border = border.map(|(bw, col)| (bw * s, col));

        let min_x = (x - 2.0).floor() as i32;
        let max_x = (x + w + 2.0).ceil() as i32;
        let min_y = (y - 2.0).floor() as i32;
        let max_y = (y + h + 2.0).ceil() as i32;

        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hx = w * 0.5;
        let hy = h * 0.5;

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = (px as f32 + 0.5 - cx).abs() - (hx - radius);
                let dy = (py as f32 + 0.5 - cy).abs() - (hy - radius);
                let out_dist = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
                let in_dist = dx.max(dy).min(0.0);
                let sdf = out_dist + in_dist - radius;

                let fill_alpha = (0.5 - sdf).clamp(0.0, 1.0);
                if fill_alpha > 0.0 {
                    self.blend_pixel(px, py, fill.with_alpha(fill_alpha));
                }

                if let Some((bw, bcol)) = border {
                    let border_sdf = (sdf + bw * 0.5).abs() - bw * 0.5;
                    let b_alpha = (0.5 - border_sdf).clamp(0.0, 1.0);
                    if b_alpha > 0.0 {
                        self.blend_pixel(px, py, bcol.with_alpha(b_alpha));
                    }
                }
            }
        }
    }

    /// Anti-aliased SDF circle fill
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: Rgba) {
        let s = self.scale;
        let (cx, cy, r) = (cx * s, cy * s, r * s);

        let min_x = (cx - r - 2.0).floor() as i32;
        let max_x = (cx + r + 2.0).ceil() as i32;
        let min_y = (cy - r - 2.0).floor() as i32;
        let max_y = (cy + r + 2.0).ceil() as i32;

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt() - r;
                let alpha = (0.5 - dist).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    self.blend_pixel(px, py, color.with_alpha(alpha));
                }
            }
        }
    }

    /// Anti-aliased SDF ring / arc (angle in radians, 0 = top, clockwise)
    pub fn stroke_arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        thickness: f32,
        start_deg: f32,
        end_deg: f32,
        color: Rgba,
    ) {
        let s = self.scale;
        let (cx, cy, r, thickness) = (cx * s, cy * s, r * s, thickness * s);

        let pad = r + thickness + 2.0;
        let min_x = (cx - pad).floor() as i32;
        let max_x = (cx + pad).ceil() as i32;
        let min_y = (cy - pad).floor() as i32;
        let max_y = (cy + pad).ceil() as i32;

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let dist_r = ((dx * dx + dy * dy).sqrt() - r).abs() - thickness * 0.5;
                let alpha_r = (0.5 - dist_r).clamp(0.0, 1.0);
                if alpha_r <= 0.0 {
                    continue;
                }

                // Angle in degrees where 0 is Up (0, -1), clockwise 0..360
                let mut deg = dx.atan2(-dy).to_degrees();
                if deg < 0.0 {
                    deg += 360.0;
                }
                let in_angle = if start_deg <= end_deg {
                    deg >= start_deg && deg <= end_deg
                } else {
                    deg >= start_deg || deg <= end_deg
                };
                if in_angle {
                    self.blend_pixel(px, py, color.with_alpha(alpha_r));
                }
            }
        }
    }

    /// Anti-aliased SDF line segment (capsule)
    pub fn stroke_segment(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        color: Rgba,
    ) {
        let s = self.scale;
        let (x0, y0, x1, y1, thickness) = (x0 * s, y0 * s, x1 * s, y1 * s, thickness * s);

        let r = thickness * 0.5;
        let min_x = (x0.min(x1) - r - 2.0).floor() as i32;
        let max_x = (x0.max(x1) + r + 2.0).ceil() as i32;
        let min_y = (y0.min(y1) - r - 2.0).floor() as i32;
        let max_y = (y0.max(y1) + r + 2.0).ceil() as i32;

        let vx = x1 - x0;
        let vy = y1 - y0;
        let len_sq = (vx * vx + vy * vy).max(0.0001);

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let wx = px as f32 + 0.5 - x0;
                let wy = py as f32 + 0.5 - y0;
                let t = ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0);
                let dx = wx - t * vx;
                let dy = wy - t * vy;
                let dist = (dx * dx + dy * dy).sqrt() - r;
                let alpha = (0.5 - dist).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    self.blend_pixel(px, py, color.with_alpha(alpha));
                }
            }
        }
    }
}

/// Draws a crisp vector icon for each DeviceKind inside a 20x20 box centered at (cx, cy)
pub fn draw_device_icon(canvas: &mut Canvas, kind: DeviceKind, cx: f32, cy: f32, color: Rgba) {
    match kind {
        DeviceKind::Headset => {
            // Headband upper arc (270 deg -> 90 deg)
            canvas.stroke_arc(cx, cy + 1.0, 6.2, 1.8, 265.0, 95.0, color);
            // Left and right earcups
            canvas.fill_rounded_rect(cx - 7.6, cy + 0.5, 3.2, 6.2, 1.5, color, None);
            canvas.fill_rounded_rect(cx + 4.4, cy + 0.5, 3.2, 6.2, 1.5, color, None);
        }
        DeviceKind::Mouse => {
            // Mouse body outline
            canvas.fill_rounded_rect(
                cx - 5.0,
                cy - 7.0,
                10.0,
                14.0,
                5.0,
                Rgba::new(0, 0, 0, 0),
                Some((1.7, color)),
            );
            // Scroll wheel
            canvas.stroke_segment(cx, cy - 4.0, cx, cy - 1.2, 1.7, color);
        }
        DeviceKind::Keyboard => {
            // Keyboard frame
            canvas.fill_rounded_rect(
                cx - 7.5,
                cy - 5.0,
                15.0,
                10.0,
                2.2,
                Rgba::new(0, 0, 0, 0),
                Some((1.5, color)),
            );
            // Key dots
            for kx in [-4.0f32, -1.3, 1.3, 4.0] {
                canvas.fill_circle(cx + kx, cy - 1.8, 0.9, color);
            }
            // Spacebar
            canvas.stroke_segment(cx - 3.0, cy + 2.0, cx + 3.0, cy + 2.0, 1.5, color);
        }
        DeviceKind::Gamepad => {
            // Controller body & grips
            canvas.fill_rounded_rect(
                cx - 7.0,
                cy - 4.5,
                14.0,
                8.0,
                3.5,
                Rgba::new(0, 0, 0, 0),
                Some((1.6, color)),
            );
            canvas.stroke_segment(cx - 5.5, cy + 1.5, cx - 6.8, cy + 5.2, 2.6, color);
            canvas.stroke_segment(cx + 5.5, cy + 1.5, cx + 6.8, cy + 5.2, 2.6, color);
            // D-pad & button
            canvas.stroke_segment(cx - 4.2, cy - 0.5, cx - 1.8, cy - 0.5, 1.3, color);
            canvas.stroke_segment(cx - 3.0, cy - 1.7, cx - 3.0, cy + 0.7, 1.3, color);
            canvas.fill_circle(cx + 3.2, cy - 1.2, 1.0, color);
            canvas.fill_circle(cx + 1.8, cy + 0.4, 1.0, color);
        }
        DeviceKind::Phone => {
            // Smartphone rounded frame
            canvas.fill_rounded_rect(
                cx - 4.8,
                cy - 7.2,
                9.6,
                14.4,
                2.2,
                Rgba::new(0, 0, 0, 0),
                Some((1.6, color)),
            );
            // Speaker notch & bottom bar
            canvas.stroke_segment(cx - 1.2, cy - 5.0, cx + 1.2, cy - 5.0, 1.1, color);
            canvas.fill_circle(cx, cy + 4.6, 0.9, color);
        }
        DeviceKind::Generic => {
            // Bluetooth rune symbol
            canvas.stroke_segment(cx, cy - 6.5, cx, cy + 6.5, 1.6, color);
            canvas.stroke_segment(cx, cy - 6.5, cx + 4.0, cy - 3.0, 1.5, color);
            canvas.stroke_segment(cx + 4.0, cy - 3.0, cx - 3.8, cy + 3.2, 1.5, color);
            canvas.stroke_segment(cx, cy + 6.5, cx + 4.0, cy + 3.0, 1.5, color);
            canvas.stroke_segment(cx + 4.0, cy + 3.0, cx - 3.8, cy - 3.2, 1.5, color);
        }
    }
}

/// High-contrast 5x7 pixel font for uppercase A-Z, digits 0-9, and HUD punctuation
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '•' => [0b00000, 0b00000, 0b01110, 0b01110, 0b01110, 0b00000, 0b00000],
        _ => [0; 7],
    }
}

pub fn draw_text_small(canvas: &mut Canvas, text: &str, mut x: f32, y: f32, color: Rgba) {
    draw_text_scaled(canvas, text, x, y, 1.35, 8.2, color);
    let _ = &mut x;
}

pub fn draw_text_scaled(
    canvas: &mut Canvas,
    text: &str,
    mut x: f32,
    y: f32,
    step: f32,
    advance: f32,
    color: Rgba,
) {
    let dot_r = step * 0.54;
    for ch in text.chars() {
        if ch == ' ' {
            x += advance * 0.65;
            continue;
        }
        let rows = glyph_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    canvas.fill_circle(x + rx as f32 * step, y + ry as f32 * step, dot_r, color);
                }
            }
        }
        x += advance;
    }
}

/// Draws a crisp little vector lightning bolt centered at (cx, cy) for charging devices
pub fn draw_lightning_bolt(canvas: &mut Canvas, cx: f32, cy: f32, scale: f32, color: Rgba) {
    let t = 1.35 * scale;
    // Upper diagonal to center-left, horizontal jog, lower diagonal to bottom
    canvas.stroke_segment(
        cx + 0.8 * scale,
        cy - 4.0 * scale,
        cx - 1.8 * scale,
        cy + 0.3 * scale,
        t,
        color,
    );
    canvas.stroke_segment(
        cx - 1.8 * scale,
        cy + 0.3 * scale,
        cx + 1.6 * scale,
        cy - 0.1 * scale,
        t,
        color,
    );
    canvas.stroke_segment(
        cx + 1.6 * scale,
        cy - 0.1 * scale,
        cx - 0.9 * scale,
        cy + 4.1 * scale,
        t,
        color,
    );
}

pub fn battery_color(percent: u8, is_connected: bool) -> Rgba {
    if !is_connected {
        return Rgba::new(148, 163, 184, 175); // Slate gray for sleeping/disconnected
    }
    if percent > 50 {
        Rgba::new(52, 211, 153, 255) // Emerald Green #34D399
    } else if percent > 20 {
        Rgba::new(251, 191, 36, 255) // Amber Orange #FBBF24
    } else {
        Rgba::new(248, 113, 113, 255) // Coral Red #F87171
    }
}

/// Returns the local bounding box (left, top, right, bottom) in physical pixels of the
/// "Grab + Settings" handle pill at the bottom
pub fn get_settings_button_local_rect(
    canvas_w: i32,
    canvas_h: i32,
    scale: f32,
) -> (i32, i32, i32, i32) {
    let s = scale.clamp(0.5, 4.0);
    let cx = canvas_w / 2;
    let cy = canvas_h - (13.0 * s).round() as i32;
    let hw = (18.0 * s).round() as i32;
    let hh = (10.0 * s).round() as i32;
    (cx - hw, cy - hh, cx + hw, cy + hh)
}

/// Draws a small gear icon centered at (cx, cy)
fn draw_settings_gear_icon(canvas: &mut Canvas, cx: f32, cy: f32, color: Rgba) {
    canvas.stroke_arc(cx, cy, 2.7, 1.35, 0.0, 360.0, color);
    for i in 0..6 {
        let angle_rad = (i as f32 * 60.0).to_radians();
        let tx = cx + angle_rad.sin() * 4.3;
        let ty = cy - angle_rad.cos() * 4.3;
        canvas.fill_circle(tx, ty, 0.95, color);
    }
}

/// Draws a 2x3 grip dots pattern (`⠿`) centered at (cx, cy) to give an unmistakable "grabbable" feel
fn draw_grip_dots(canvas: &mut Canvas, cx: f32, cy: f32, color: Rgba) {
    for dx in [-3.2f32, 0.0, 3.2] {
        for dy in [-1.8f32, 1.8] {
            canvas.fill_circle(cx + dx, cy + dy, 1.0, color);
        }
    }
}

/// Returns the hovered device index and its vertical center Y (in local physical canvas coords)
/// if cursor is over a device slot
pub fn hit_test_device_slot(
    local_x: i32,
    local_y: i32,
    device_count: usize,
    show_percentage: bool,
    scale: f32,
) -> Option<(usize, i32)> {
    if device_count == 0 {
        return None;
    }
    let s = scale.clamp(0.5, 4.0);
    let (pill_w, slot_h, pad_y): (f32, f32, f32) = if show_percentage {
        (42.0, 44.0, 5.0)
    } else {
        (36.0, 30.0, 3.0)
    };
    let ox = 4.0;
    let oy = 4.0;
    let pill_h = pad_y * 2.0 + (device_count as f32) * slot_h;

    let lx = local_x as f32 / s;
    let ly = local_y as f32 / s;
    if lx < ox || lx > ox + pill_w || ly < oy || ly > oy + pill_h {
        return None;
    }

    let rel_y = (ly - (oy + pad_y)).max(0.0);
    let idx = ((rel_y / slot_h) as usize).min(device_count - 1);
    let slot_cy = ((oy + pad_y + (idx as f32 + 0.5) * slot_h) * s).round() as i32;
    Some((idx, slot_cy))
}

/// Renders a sleek, floating dark-glass hover tooltip for a single device:
/// - Standard devices: `[colored dot] DEVICE NAME  59% [lightning if charging]`
/// - Earbuds with per-component telemetry (AirPods, Beats, Galaxy Buds): adds a second line
///   with individual color-coded `G:XX%  D:XX%  B:XX%` levels and per-component charging bolts.
pub fn render_device_tooltip(dev: &WirelessDevice, scale: f32) -> Canvas {
    // Trim long device names cleanly to max 22 chars so tooltip stays sleek
    let short_name: String = dev
        .name
        .chars()
        .take(22)
        .collect::<String>()
        .trim()
        .to_string();

    let status_part = if !dev.is_connected && dev.battery_percent == 0 {
        "OFF".to_string()
    } else if !dev.is_connected {
        format!("{}% (OFF)", dev.battery_percent)
    } else {
        format!("{}%", dev.battery_percent)
    };

    let step = 1.25f32;
    let advance = 7.4f32;
    let measure = |s: &str, adv: f32| -> f32 {
        s.chars()
            .map(|c| if c == ' ' { adv * 0.65 } else { adv })
            .sum()
    };

    let name_w = measure(&short_name, advance);
    let pct_w = measure(&status_part, advance);
    let bolt_w = if dev.is_charging { 12.0 } else { 0.0 };

    let pad_x = 10.0;
    let dot_zone = 12.0;
    let gap = 9.0;
    let top_row_w = dot_zone + name_w + gap + pct_w + bolt_w;

    // Collect optional G / D / B earbud breakdown
    let mut sub_items: Vec<(&'static str, u8, bool)> = Vec::new();
    if let Some(d) = dev.details {
        if let Some(l) = d.left {
            sub_items.push(("G:", l, d.left_charging));
        }
        if let Some(r) = d.right {
            sub_items.push(("D:", r, d.right_charging));
        }
        if let Some(c) = d.case {
            sub_items.push(("B:", c, d.case_charging));
        }
    }

    let sub_step = 1.05f32;
    let sub_adv = 6.2f32;
    let sub_item_gap = 10.0f32;
    let sub_row_w: f32 = if sub_items.is_empty() {
        0.0
    } else {
        let mut w = 0.0;
        for (idx, (lbl, pct, chg)) in sub_items.iter().enumerate() {
            if idx > 0 {
                w += sub_item_gap;
            }
            w += measure(lbl, sub_adv) + measure(&format!("{}%", pct), sub_adv);
            if *chg {
                w += 9.5;
            }
        }
        w
    };

    let has_details = !sub_items.is_empty();
    let pill_w: f32 = pad_x + top_row_w.max(sub_row_w) + pad_x;
    let pill_h: f32 = if has_details { 44.0 } else { 26.0 };

    let canvas_w = (pill_w + 8.0).ceil() as i32;
    let canvas_h = (pill_h + 8.0).ceil() as i32;
    let mut canvas = Canvas::new_scaled(canvas_w, canvas_h, scale);

    let ox = 4.0;
    let oy = 4.0;
    let radius = if has_details { 11.5 } else { pill_h * 0.5 };

    // Drop shadow + dark glass body
    canvas.fill_rounded_rect(
        ox,
        oy + 1.5,
        pill_w,
        pill_h,
        radius,
        Rgba::new(0, 0, 0, 115),
        None,
    );
    canvas.fill_rounded_rect(
        ox,
        oy,
        pill_w,
        pill_h,
        radius,
        Rgba::new(15, 19, 28, 236),
        Some((1.0, Rgba::new(255, 255, 255, 34))),
    );

    let b_col = battery_color(dev.battery_percent, dev.is_connected);
    let top_cy = if has_details { oy + 13.0 } else { oy + pill_h * 0.5 };

    // Status dot
    canvas.fill_circle(ox + pad_x + 3.0, top_cy, 3.2, b_col);

    // Device Name
    let text_y = top_cy - 3.8;
    let name_x = ox + pad_x + dot_zone;
    draw_text_scaled(
        &mut canvas,
        &short_name,
        name_x,
        text_y,
        step,
        advance,
        Rgba::new(226, 232, 240, 245),
    );

    // Battery Percentage in battery color
    let pct_x = name_x + name_w + gap;
    draw_text_scaled(&mut canvas, &status_part, pct_x, text_y, step, advance, b_col);

    // Charging lightning bolt inside tooltip
    if dev.is_charging {
        draw_lightning_bolt(
            &mut canvas,
            pct_x + pct_w + 5.0,
            top_cy,
            0.95,
            Rgba::new(56, 189, 248, 255),
        );
    }

    // Second line: G / D / B breakdown
    if has_details {
        // Subtle separator line
        canvas.stroke_segment(
            ox + pad_x,
            oy + 23.0,
            ox + pill_w - pad_x,
            oy + 23.0,
            0.8,
            Rgba::new(255, 255, 255, 24),
        );

        let sub_cy = oy + 33.5;
        let sub_y = sub_cy - 3.2;
        let mut sx = ox + pad_x;
        let lbl_col = Rgba::new(148, 163, 184, 235);
        for (idx, (lbl, pct, chg)) in sub_items.iter().enumerate() {
            if idx > 0 {
                sx += sub_item_gap;
            }
            draw_text_scaled(&mut canvas, lbl, sx, sub_y, sub_step, sub_adv, lbl_col);
            sx += measure(lbl, sub_adv);

            let pct_str = format!("{}%", pct);
            let item_col = battery_color(*pct, true);
            draw_text_scaled(&mut canvas, &pct_str, sx, sub_y, sub_step, sub_adv, item_col);
            sx += measure(&pct_str, sub_adv);

            if *chg {
                draw_lightning_bolt(
                    &mut canvas,
                    sx + 4.0,
                    sub_cy,
                    0.75,
                    Rgba::new(56, 189, 248, 255),
                );
                sx += 9.5;
            }
        }
    }

    canvas
}

/// Renders the vertical BluePill HUD overlay into a Premultiplied ARGB Canvas.
/// - When 1 device is shown without percentage text: renders a PERFECT CIRCLE (`36x36`) with minimal padding!
/// - When not hovered: background is ultra-subtle/translucent so only the rings & icons stand out.
/// - When hovered: reveals a tactile "Grab Grip + Settings Gear" capsule handle underneath.
/// - `anim_phase` (0.0..1.0): drives the smooth charging shimmer/pulse animation when any device is charging.
pub fn render_pill_overlay(
    devices: &[WirelessDevice],
    show_percentage: bool,
    is_overlay_hovered: bool,
    is_btn_hovered: bool,
    is_dragging: bool,
    anim_phase: f32,
    scale: f32,
) -> Canvas {
    let count = devices.len().max(1);

    // Compact geometry: when count == 1 and !show_percentage, pill_w == pill_h == 36.0 (perfect circle!)
    let (pill_w, slot_h, pad_y): (f32, f32, f32) = if show_percentage {
        (42.0, 44.0, 5.0)
    } else {
        (36.0, 30.0, 3.0)
    };
    let pill_h = pad_y * 2.0 + (count as f32) * slot_h;

    // Reserve 24px below the pill for the hover-only Grab/Settings handle capsule
    let btn_zone_h = 24.0;
    let canvas_w = (pill_w + 8.0) as i32;
    let canvas_h = (pill_h + btn_zone_h + 6.0) as i32;
    let mut canvas = Canvas::new_scaled(canvas_w, canvas_h, scale);

    let ox = 4.0;
    let oy = 4.0;
    let cx = ox + pill_w * 0.5;
    let radius = (pill_w * 0.5).min(pill_h * 0.5);

    // 1. Subtle outer drop shadow (much lighter when not hovered)
    let shadow_alpha = if is_overlay_hovered { 85 } else { 28 };
    canvas.fill_rounded_rect(
        ox,
        oy + 1.0,
        pill_w,
        pill_h,
        radius,
        Rgba::new(0, 0, 0, shadow_alpha),
        None,
    );

    // 2. Background without border: very subtle when idle, clearer when hovered
    let bg = if is_overlay_hovered {
        Rgba::new(15, 18, 26, 185)
    } else {
        Rgba::new(15, 18, 26, 72) // Low-visibility translucent background when not hovered
    };

    canvas.fill_rounded_rect(ox, oy, pill_w, pill_h, radius, bg, None);

    // 3. Render stacked devices vertically (icon + circular battery ring around it)
    if devices.is_empty() {
        let ring_cy = oy + pill_h * 0.5;
        canvas.stroke_arc(
            cx,
            ring_cy,
            12.2,
            2.1,
            0.0,
            360.0,
            Rgba::new(255, 255, 255, 28),
        );
        draw_device_icon(
            &mut canvas,
            DeviceKind::Generic,
            cx,
            ring_cy,
            Rgba::new(148, 163, 184, 190),
        );
    } else {
        for (i, dev) in devices.iter().enumerate() {
            let slot_top = oy + pad_y + (i as f32) * slot_h;

            // Subtle horizontal divider between stacked devices
            if i > 0 {
                canvas.stroke_segment(
                    ox + 8.0,
                    slot_top,
                    ox + pill_w - 8.0,
                    slot_top,
                    1.0,
                    Rgba::new(255, 255, 255, if is_overlay_hovered { 24 } else { 12 }),
                );
            }

            let b_col = battery_color(dev.battery_percent, dev.is_connected);
            let icon_col = if dev.is_connected {
                Rgba::new(241, 245, 249, 245)
            } else {
                Rgba::new(148, 163, 184, 150)
            };

            let ring_cy = if show_percentage {
                slot_top + 15.0
            } else {
                slot_top + slot_h * 0.5
            };
            let ring_r = 12.2;

            // Background track ring
            canvas.stroke_arc(
                cx,
                ring_cy,
                ring_r,
                2.2,
                0.0,
                360.0,
                Rgba::new(255, 255, 255, if is_overlay_hovered { 32 } else { 20 }),
            );

            // Colored battery progress ring around the icon
            if dev.battery_percent > 0 {
                let sweep = ((dev.battery_percent.min(100) as f32) / 100.0) * 359.9;
                if dev.is_charging {
                    // Smooth breathing brightness pulse while charging
                    let pulse = 0.72 + 0.28 * (anim_phase * std::f32::consts::TAU).sin();
                    let ring_col = b_col.with_alpha(pulse);
                    canvas.stroke_arc(cx, ring_cy, ring_r, 2.35, 0.0, sweep, ring_col);

                    // Animated electric shimmer arc gliding smoothly along the ring
                    let shimmer_start = (anim_phase * 360.0) % 360.0;
                    let shimmer_end = (shimmer_start + 55.0) % 360.0;
                    canvas.stroke_arc(
                        cx,
                        ring_cy,
                        ring_r,
                        2.5,
                        shimmer_start,
                        shimmer_end,
                        Rgba::new(56, 189, 248, 210),
                    );
                } else {
                    canvas.stroke_arc(cx, ring_cy, ring_r, 2.3, 0.0, sweep, b_col);
                }
            }

            // Device vector pictogram centered inside the battery ring
            draw_device_icon(&mut canvas, dev.kind, cx, ring_cy, icon_col);

            // Animated vector lightning bolt badge on top-right of the ring when charging
            if dev.is_charging {
                let bolt_pulse = 0.75 + 0.25 * (anim_phase * std::f32::consts::TAU).cos();
                canvas.fill_circle(
                    cx + 9.2,
                    ring_cy - 9.2,
                    4.8,
                    Rgba::new(15, 23, 42, 235),
                );
                draw_lightning_bolt(
                    &mut canvas,
                    cx + 9.2,
                    ring_cy - 9.2,
                    0.85,
                    Rgba::new(56, 189, 248, (255.0 * bolt_pulse) as u8),
                );
            }

            // Optional percentage text centered below the ring (off by default)
            if show_percentage {
                let text_str = if !dev.is_connected && dev.battery_percent == 0 {
                    "--".to_string()
                } else {
                    format!("{}%", dev.battery_percent)
                };
                let text_w = (text_str.len() as f32) * 8.2 - 1.5;
                let text_x = (cx - text_w * 0.5).max(ox + 2.5);
                let text_col = if dev.is_connected {
                    Rgba::new(226, 232, 240, 235)
                } else {
                    Rgba::new(148, 163, 184, 155)
                };
                draw_text_small(&mut canvas, &text_str, text_x, slot_top + 31.0, text_col);
            }
        }
    }

    // 4. Tactile "Grab Grip + Settings" capsule handle below the pill — ONLY visible when mouse hovers the overlay!
    if is_overlay_hovered || is_dragging {
        let handle_w = 34.0;
        let handle_h = 16.0;
        let hx = cx - handle_w * 0.5;
        let hy = (canvas_h as f32) - handle_h - 5.0;
        let h_rad = handle_h * 0.5;

        // Shadow
        canvas.fill_rounded_rect(
            hx,
            hy + 1.0,
            handle_w,
            handle_h,
            h_rad,
            Rgba::new(0, 0, 0, 110),
            None,
        );

        let handle_bg = if is_dragging {
            Rgba::new(24, 55, 82, 250)
        } else if is_btn_hovered {
            Rgba::new(30, 41, 59, 245)
        } else {
            Rgba::new(18, 22, 32, 225)
        };
        let handle_border = if is_dragging || is_btn_hovered {
            Rgba::new(56, 189, 248, 235)
        } else {
            Rgba::new(255, 255, 255, 65)
        };

        canvas.fill_rounded_rect(
            hx,
            hy,
            handle_w,
            handle_h,
            h_rad,
            handle_bg,
            Some((1.15, handle_border)),
        );

        let fg_col = if is_dragging || is_btn_hovered {
            Rgba::new(56, 189, 248, 255)
        } else {
            Rgba::new(203, 213, 225, 230)
        };

        let h_cy = hy + handle_h * 0.5;
        // Left side of handle: 6-dot grab grip (`⠿`)
        draw_grip_dots(&mut canvas, cx - 6.0, h_cy, fg_col);
        // Subtle separator line
        canvas.stroke_segment(
            cx + 0.5,
            hy + 3.8,
            cx + 0.5,
            hy + handle_h - 3.8,
            1.0,
            Rgba::new(255, 255, 255, 35),
        );
        // Right side of handle: Settings gear (`⚙`)
        draw_settings_gear_icon(&mut canvas, cx + 8.0, h_cy, fg_col);
    }

    canvas
}

pub const SLIDER_CANVAS_W: i32 = 228;
pub const SLIDER_CANVAS_H: i32 = 72;
const SLIDER_TRACK_X0: f32 = 20.0;
const SLIDER_TRACK_X1: f32 = 208.0;

/// Maps a local physical X coordinate inside the opacity slider canvas to `0.00..=1.00`.
pub fn slider_x_to_opacity(local_x: i32, scale: f32) -> f32 {
    let s = scale.clamp(0.5, 4.0);
    let lx = local_x as f32 / s;
    let t = ((lx - SLIDER_TRACK_X0) / (SLIDER_TRACK_X1 - SLIDER_TRACK_X0)).clamp(0.0, 1.0);
    (t * 100.0).round() / 100.0
}

/// Renders a sleek dark-glass floating opacity slider (`0.00` .. `1.00`) matching BluePill's HUD.
pub fn render_opacity_slider(opacity: f32, is_dragging: bool, scale: f32) -> Canvas {
    let op = opacity.clamp(0.0, 1.0);
    let mut canvas = Canvas::new_scaled(SLIDER_CANVAS_W, SLIDER_CANVAS_H, scale);

    let ox = 4.0;
    let oy = 4.0;
    let w = (SLIDER_CANVAS_W - 8) as f32;
    let h = (SLIDER_CANVAS_H - 8) as f32;
    let radius = 12.0;

    // Drop shadow + dark glass body
    canvas.fill_rounded_rect(ox, oy + 2.0, w, h, radius, Rgba::new(0, 0, 0, 130), None);
    canvas.fill_rounded_rect(
        ox,
        oy,
        w,
        h,
        radius,
        Rgba::new(15, 19, 28, 242),
        Some((1.0, Rgba::new(255, 255, 255, 40))),
    );

    // Header row: "OPACITE" on left, numeric "0.78" on right
    let hdr_y = oy + 10.0;
    draw_text_scaled(
        &mut canvas,
        "OPACITE",
        SLIDER_TRACK_X0,
        hdr_y,
        1.15,
        6.9,
        Rgba::new(226, 232, 240, 245),
    );
    let val_str = format!("{:.2}", op);
    let val_w = val_str.len() as f32 * 6.9;
    draw_text_scaled(
        &mut canvas,
        &val_str,
        SLIDER_TRACK_X1 - val_w + 1.5,
        hdr_y,
        1.15,
        6.9,
        Rgba::new(52, 211, 153, 255),
    );

    // Track + active emerald fill
    let track_cy = oy + 34.0;
    let track_h = 5.0;
    let track_w = SLIDER_TRACK_X1 - SLIDER_TRACK_X0;
    canvas.fill_rounded_rect(
        SLIDER_TRACK_X0,
        track_cy - track_h * 0.5,
        track_w,
        track_h,
        track_h * 0.5,
        Rgba::new(255, 255, 255, 34),
        None,
    );

    let thumb_x = SLIDER_TRACK_X0 + track_w * op;
    let fill_w = (thumb_x - SLIDER_TRACK_X0).max(0.0);
    if fill_w > 1.0 {
        canvas.fill_rounded_rect(
            SLIDER_TRACK_X0,
            track_cy - track_h * 0.5,
            fill_w,
            track_h,
            track_h * 0.5,
            Rgba::new(52, 211, 153, 235),
            None,
        );
    }

    // Draggable thumb knob
    let knob_r = if is_dragging { 7.6 } else { 6.6 };
    canvas.fill_circle(
        thumb_x,
        track_cy + 1.0,
        knob_r + 1.0,
        Rgba::new(0, 0, 0, 95),
    );
    canvas.fill_circle(thumb_x, track_cy, knob_r, Rgba::new(241, 245, 249, 255));
    let ring_col = if is_dragging {
        Rgba::new(56, 189, 248, 255)
    } else {
        Rgba::new(52, 211, 153, 255)
    };
    canvas.stroke_arc(thumb_x, track_cy, knob_r - 0.8, 1.6, 0.0, 360.0, ring_col);

    // Scale labels: 0.0 / 0.5 / 1.0
    let lbl_y = oy + 48.0;
    let lbl_col = Rgba::new(148, 163, 184, 185);
    draw_text_scaled(&mut canvas, "0.0", SLIDER_TRACK_X0, lbl_y, 0.95, 5.6, lbl_col);
    draw_text_scaled(
        &mut canvas,
        "0.5",
        (SLIDER_TRACK_X0 + SLIDER_TRACK_X1) * 0.5 - 8.0,
        lbl_y,
        0.95,
        5.6,
        lbl_col,
    );
    draw_text_scaled(
        &mut canvas,
        "1.0",
        SLIDER_TRACK_X1 - 15.5,
        lbl_y,
        0.95,
        5.6,
        lbl_col,
    );

    canvas
}

/// Converts a premultiplied-alpha BGRA canvas into straight-alpha BGRA pixels suitable for Win32
/// `CreateBitmap` / `CreateIconIndirect`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn canvas_to_straight_bgra(canvas: &Canvas) -> Vec<u32> {
    canvas
        .pixels
        .iter()
        .map(|&p| {
            let a = (p >> 24) & 0xFF;
            if a == 0 {
                return 0;
            }
            if a == 255 {
                return p;
            }
            let r = ((((p >> 16) & 0xFF) * 255 + a / 2) / a).min(255);
            let g = ((((p >> 8) & 0xFF) * 255 + a / 2) / a).min(255);
            let b = (((p & 0xFF) * 255 + a / 2) / a).min(255);
            (a << 24) | (r << 16) | (g << 8) | b
        })
        .collect()
}

/// Renders a crisp HiDPI System Tray icon (`size x size`, typically 32x32):
/// - With a device: Style A (colored battery ring + vector device glyph + charging bolt) over a
///   subtle dark circular disc so it stays high-contrast on both dark and light Windows taskbars.
/// - Without any connected device: vector two-tone BluePill capsule.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn render_tray_icon(device: Option<&WirelessDevice>, size: i32) -> Vec<u32> {
    let sz = size.max(16);
    let scale = sz as f32 / 28.0;
    let mut canvas = Canvas::new_scaled(28, 28, scale);
    let cx = 14.0;
    let cy = 14.0;

    if let Some(dev) = device {
        // Subtle dark circular backing for guaranteed legibility on both light & dark taskbars
        canvas.fill_circle(cx, cy, 13.0, Rgba::new(15, 19, 28, 225));

        let ring_r = 11.4;
        // Track ring
        canvas.stroke_arc(
            cx,
            cy,
            ring_r,
            2.5,
            0.0,
            360.0,
            Rgba::new(255, 255, 255, 48),
        );

        let ring_col = if dev.is_charging {
            Rgba::new(56, 214, 255, 255)
        } else {
            battery_color(dev.battery_percent, dev.is_connected)
        };

        if dev.battery_percent > 0 {
            let sweep = ((dev.battery_percent.min(100) as f32) / 100.0) * 359.9;
            canvas.stroke_arc(cx, cy, ring_r, 2.75, 0.0, sweep, ring_col);
        }

        let icon_col = if dev.is_connected {
            Rgba::new(244, 247, 252, 255)
        } else {
            Rgba::new(148, 163, 184, 180)
        };
        draw_device_icon(&mut canvas, dev.kind, cx, cy, icon_col);

        if dev.is_charging {
            canvas.fill_circle(22.3, 22.3, 5.2, Rgba::new(15, 19, 28, 245));
            draw_lightning_bolt(&mut canvas, 22.3, 22.3, 0.92, Rgba::new(56, 214, 255, 255));
        }
    } else {
        // Fallback two-tone BluePill capsule icon
        let pill_x = 2.5;
        let pill_y = 6.5;
        let pill_w = 23.0;
        let pill_h = 15.0;
        let pill_r = 7.5;
        canvas.fill_rounded_rect(
            pill_x,
            pill_y,
            pill_w,
            pill_h,
            pill_r,
            Rgba::new(52, 211, 153, 255),
            None,
        );
        // Clip left half to Sky Blue
        let half_px = canvas.width / 2;
        for y in 0..canvas.height {
            for x in 0..half_px {
                let idx = (y * canvas.width + x) as usize;
                let p = canvas.pixels[idx];
                let a = (p >> 24) & 0xFF;
                if a > 0 {
                    let pr = (56u32 * a + 127) / 255;
                    let pg = (189u32 * a + 127) / 255;
                    let pb = (248u32 * a + 127) / 255;
                    canvas.pixels[idx] = (a << 24) | (pr << 16) | (pg << 8) | pb;
                }
            }
        }
    }

    canvas_to_straight_bgra(&canvas)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum TrayFlyoutHit {
    None,
    Refresh,
    Settings,
    ToggleOverlay,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub const FLYOUT_CANVAS_W: i32 = 286;
#[cfg_attr(not(windows), allow(dead_code))]
const FLYOUT_HEADER_H: f32 = 34.0;
#[cfg_attr(not(windows), allow(dead_code))]
const FLYOUT_FOOTER_H: f32 = 34.0;
#[cfg_attr(not(windows), allow(dead_code))]
const FLYOUT_ROW_H: f32 = 42.0;
#[cfg_attr(not(windows), allow(dead_code))]
const FLYOUT_ROW_DETAILS_H: f32 = 55.0;
#[cfg_attr(not(windows), allow(dead_code))]
const FLYOUT_EMPTY_H: f32 = 42.0;

#[cfg_attr(not(windows), allow(dead_code))]
fn flyout_has_earbud_details(dev: &WirelessDevice) -> bool {
    dev.details
        .map(|d| d.left.is_some() || d.right.is_some() || d.case.is_some())
        .unwrap_or(false)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn flyout_logical_height(devices: &[WirelessDevice]) -> f32 {
    let list_h: f32 = if devices.is_empty() {
        FLYOUT_EMPTY_H
    } else {
        devices
            .iter()
            .take(8)
            .map(|d| {
                if flyout_has_earbud_details(d) {
                    FLYOUT_ROW_DETAILS_H
                } else {
                    FLYOUT_ROW_H
                }
            })
            .sum()
    };
    // 4px top margin + header + list + footer + 4px bottom margin
    8.0 + FLYOUT_HEADER_H + list_h + FLYOUT_FOOTER_H
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn flyout_hit_test(
    local_x: i32,
    local_y: i32,
    devices: &[WirelessDevice],
    scale: f32,
) -> TrayFlyoutHit {
    let s = scale.clamp(0.5, 4.0);
    let lx = local_x as f32 / s;
    let ly = local_y as f32 / s;
    let ox = 4.0;
    let oy = 4.0;
    let panel_w = (FLYOUT_CANVAS_W - 8) as f32;
    let total_h = flyout_logical_height(devices);
    let panel_h = total_h - 8.0;

    // Header buttons (right side): Refresh [panel_w - 54..panel_w - 32], Settings [panel_w - 28..panel_w - 6]
    let btn_y0 = oy + 7.0;
    let btn_y1 = oy + 27.0;
    if ly >= btn_y0 && ly <= btn_y1 {
        let ref_x0 = ox + panel_w - 56.0;
        let ref_x1 = ox + panel_w - 34.0;
        let set_x0 = ox + panel_w - 30.0;
        let set_x1 = ox + panel_w - 8.0;
        if lx >= ref_x0 && lx <= ref_x1 {
            return TrayFlyoutHit::Refresh;
        }
        if lx >= set_x0 && lx <= set_x1 {
            return TrayFlyoutHit::Settings;
        }
    }

    // Footer overlay toggle pill
    let footer_y0 = oy + panel_h - FLYOUT_FOOTER_H + 5.0;
    let footer_y1 = oy + panel_h - 5.0;
    if ly >= footer_y0 && ly <= footer_y1 && lx >= ox + 10.0 && lx <= ox + panel_w - 10.0 {
        return TrayFlyoutHit::ToggleOverlay;
    }

    TrayFlyoutHit::None
}

#[cfg_attr(not(windows), allow(dead_code))]
fn draw_refresh_icon(canvas: &mut Canvas, cx: f32, cy: f32, color: Rgba) {
    canvas.stroke_arc(cx, cy, 4.2, 1.35, 35.0, 325.0, color);
    // Small arrowhead near top-right of the arc
    canvas.stroke_segment(cx + 1.8, cy - 4.4, cx + 4.3, cy - 2.9, 1.25, color);
    canvas.stroke_segment(cx + 4.3, cy - 2.9, cx + 2.3, cy - 1.2, 1.25, color);
}

/// Renders the dark-glass System Tray flyout panel anchored above the Windows taskbar.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn render_tray_flyout(
    devices: &[WirelessDevice],
    overlay_visible: bool,
    hovered: TrayFlyoutHit,
    scale: f32,
) -> Canvas {
    let total_h = flyout_logical_height(devices);
    let canvas_h = total_h.ceil() as i32;
    let mut canvas = Canvas::new_scaled(FLYOUT_CANVAS_W, canvas_h, scale);

    let ox = 4.0;
    let oy = 4.0;
    let panel_w = (FLYOUT_CANVAS_W - 8) as f32;
    let panel_h = total_h - 8.0;

    let measure = |s: &str, adv: f32| -> f32 {
        s.chars()
            .map(|c| if c == ' ' { adv * 0.65 } else { adv })
            .sum()
    };

    // Drop shadow + dark-glass panel
    canvas.fill_rounded_rect(
        ox,
        oy + 2.0,
        panel_w,
        panel_h,
        12.0,
        Rgba::new(0, 0, 0, 135),
        None,
    );
    canvas.fill_rounded_rect(
        ox,
        oy,
        panel_w,
        panel_h,
        12.0,
        Rgba::new(15, 19, 28, 244),
        Some((1.0, Rgba::new(255, 255, 255, 42))),
    );

    // 1. Header: mini BluePill dot + title + active count + Refresh / Settings buttons
    let hdr_cy = oy + FLYOUT_HEADER_H * 0.5;
    canvas.fill_rounded_rect(
        ox + 12.0,
        hdr_cy - 4.0,
        7.0,
        8.0,
        3.5,
        Rgba::new(56, 189, 248, 255),
        None,
    );
    canvas.fill_rounded_rect(
        ox + 17.0,
        hdr_cy - 4.0,
        7.0,
        8.0,
        3.5,
        Rgba::new(52, 211, 153, 255),
        None,
    );
    draw_text_scaled(
        &mut canvas,
        "BLUEPILL",
        ox + 30.0,
        hdr_cy - 3.6,
        1.15,
        6.9,
        Rgba::new(241, 245, 249, 250),
    );

    let active_count = devices.iter().filter(|d| d.is_connected).count();
    let badge_txt = format!("{} ACTIF{}", active_count, if active_count > 1 { "S" } else { "" });
    draw_text_scaled(
        &mut canvas,
        &badge_txt,
        ox + 92.0,
        hdr_cy - 3.0,
        0.95,
        5.8,
        Rgba::new(148, 163, 184, 215),
    );

    // Refresh button
    let ref_x0 = ox + panel_w - 56.0;
    let btn_y0 = oy + 7.0;
    let ref_bg = if hovered == TrayFlyoutHit::Refresh {
        Rgba::new(255, 255, 255, 34)
    } else {
        Rgba::new(255, 255, 255, 14)
    };
    canvas.fill_rounded_rect(ref_x0, btn_y0, 22.0, 20.0, 6.0, ref_bg, None);
    draw_refresh_icon(
        &mut canvas,
        ref_x0 + 11.0,
        btn_y0 + 10.0,
        if hovered == TrayFlyoutHit::Refresh {
            Rgba::new(56, 214, 255, 255)
        } else {
            Rgba::new(203, 213, 225, 235)
        },
    );

    // Settings gear button
    let set_x0 = ox + panel_w - 30.0;
    let set_bg = if hovered == TrayFlyoutHit::Settings {
        Rgba::new(255, 255, 255, 34)
    } else {
        Rgba::new(255, 255, 255, 14)
    };
    canvas.fill_rounded_rect(set_x0, btn_y0, 22.0, 20.0, 6.0, set_bg, None);
    draw_settings_gear_icon(
        &mut canvas,
        set_x0 + 11.0,
        btn_y0 + 10.0,
        if hovered == TrayFlyoutHit::Settings {
            Rgba::new(255, 255, 255, 255)
        } else {
            Rgba::new(203, 213, 225, 235)
        },
    );

    // Header divider
    let mut cur_y = oy + FLYOUT_HEADER_H;
    canvas.stroke_segment(
        ox + 10.0,
        cur_y,
        ox + panel_w - 10.0,
        cur_y,
        0.8,
        Rgba::new(255, 255, 255, 26),
    );

    // 2. Device rows
    if devices.is_empty() {
        let msg = "AUCUN APPAREIL DETECTE";
        let mw = measure(msg, 6.1);
        draw_text_scaled(
            &mut canvas,
            msg,
            ox + (panel_w - mw) * 0.5,
            cur_y + (FLYOUT_EMPTY_H - 7.0) * 0.5,
            1.02,
            6.1,
            Rgba::new(148, 163, 184, 215),
        );
        cur_y += FLYOUT_EMPTY_H;
    } else {
        for (idx, dev) in devices.iter().take(8).enumerate() {
            let has_det = flyout_has_earbud_details(dev);
            let row_h = if has_det {
                FLYOUT_ROW_DETAILS_H
            } else {
                FLYOUT_ROW_H
            };

            if idx > 0 {
                canvas.stroke_segment(
                    ox + 14.0,
                    cur_y,
                    ox + panel_w - 14.0,
                    cur_y,
                    0.7,
                    Rgba::new(255, 255, 255, 16),
                );
            }

            let ring_cx = ox + 25.0;
            let ring_cy = cur_y + 21.0;
            let ring_r = 11.2;
            let b_col = if dev.is_charging {
                Rgba::new(56, 214, 255, 255)
            } else {
                battery_color(dev.battery_percent, dev.is_connected)
            };
            let icon_col = if dev.is_connected {
                Rgba::new(241, 245, 249, 245)
            } else {
                Rgba::new(148, 163, 184, 155)
            };

            canvas.stroke_arc(
                ring_cx,
                ring_cy,
                ring_r,
                2.1,
                0.0,
                360.0,
                Rgba::new(255, 255, 255, 28),
            );
            if dev.battery_percent > 0 {
                let sweep = ((dev.battery_percent.min(100) as f32) / 100.0) * 359.9;
                canvas.stroke_arc(ring_cx, ring_cy, ring_r, 2.25, 0.0, sweep, b_col);
            }
            draw_device_icon(&mut canvas, dev.kind, ring_cx, ring_cy, icon_col);
            if dev.is_charging {
                canvas.fill_circle(
                    ring_cx + 8.4,
                    ring_cy - 8.4,
                    4.4,
                    Rgba::new(15, 19, 28, 240),
                );
                draw_lightning_bolt(
                    &mut canvas,
                    ring_cx + 8.4,
                    ring_cy - 8.4,
                    0.78,
                    Rgba::new(56, 214, 255, 255),
                );
            }

            // Device name (trimmed cleanly)
            let short_name: String = dev
                .name
                .chars()
                .take(22)
                .collect::<String>()
                .trim()
                .to_string();
            let name_x = ox + 46.0;
            let name_y = cur_y + 9.0;
            let name_col = if dev.is_connected {
                Rgba::new(236, 242, 249, 248)
            } else {
                Rgba::new(148, 163, 184, 180)
            };
            draw_text_scaled(&mut canvas, &short_name, name_x, name_y, 1.08, 6.5, name_col);

            // Right-aligned percentage (+ lightning bolt when charging)
            let pct_txt = if !dev.is_connected && dev.battery_percent == 0 {
                "OFF".to_string()
            } else {
                format!("{}%", dev.battery_percent)
            };
            let pct_adv = 6.8;
            let pct_w = measure(&pct_txt, pct_adv);
            let bolt_space = if dev.is_charging { 10.5 } else { 0.0 };
            let pct_x = ox + panel_w - 12.0 - bolt_space - pct_w;
            draw_text_scaled(&mut canvas, &pct_txt, pct_x, name_y - 0.3, 1.15, pct_adv, b_col);
            if dev.is_charging {
                draw_lightning_bolt(
                    &mut canvas,
                    ox + panel_w - 15.5,
                    name_y + 3.5,
                    0.88,
                    Rgba::new(56, 214, 255, 255),
                );
            }

            // Sleek horizontal progress bar under device name
            let bar_x = name_x;
            let bar_y = cur_y + 25.0;
            let bar_w = panel_w - (bar_x - ox) - 12.0;
            let bar_h = 4.2;
            canvas.fill_rounded_rect(
                bar_x,
                bar_y,
                bar_w,
                bar_h,
                bar_h * 0.5,
                Rgba::new(255, 255, 255, 26),
                None,
            );
            let fill_w = (bar_w * (dev.battery_percent.min(100) as f32 / 100.0)).max(0.0);
            if fill_w > 1.0 {
                canvas.fill_rounded_rect(
                    bar_x,
                    bar_y,
                    fill_w.max(bar_h),
                    bar_h,
                    bar_h * 0.5,
                    b_col,
                    None,
                );
            }

            // Optional G / D / B earbud breakdown line
            if has_det {
                if let Some(det) = dev.details {
                    let mut sub_items: Vec<(&'static str, u8, bool)> = Vec::new();
                    if let Some(l) = det.left {
                        sub_items.push(("G:", l, det.left_charging));
                    }
                    if let Some(r) = det.right {
                        sub_items.push(("D:", r, det.right_charging));
                    }
                    if let Some(c) = det.case {
                        sub_items.push(("B:", c, det.case_charging));
                    }
                    let sub_step = 0.95;
                    let sub_adv = 5.7;
                    let sub_y = cur_y + 36.5;
                    let sub_cy = sub_y + 3.2;
                    let mut sx = name_x;
                    let lbl_col = Rgba::new(148, 163, 184, 225);
                    for (si, (lbl, pct, chg)) in sub_items.iter().enumerate() {
                        if si > 0 {
                            sx += 10.0;
                        }
                        draw_text_scaled(&mut canvas, lbl, sx, sub_y, sub_step, sub_adv, lbl_col);
                        sx += measure(lbl, sub_adv);
                        let pstr = format!("{}%", pct);
                        let scol = if *chg {
                            Rgba::new(56, 214, 255, 255)
                        } else {
                            battery_color(*pct, true)
                        };
                        draw_text_scaled(&mut canvas, &pstr, sx, sub_y, sub_step, sub_adv, scol);
                        sx += measure(&pstr, sub_adv);
                        if *chg {
                            draw_lightning_bolt(
                                &mut canvas,
                                sx + 4.0,
                                sub_cy,
                                0.72,
                                Rgba::new(56, 214, 255, 255),
                            );
                            sx += 9.0;
                        }
                    }
                }
            }

            cur_y += row_h;
        }
    }

    // Footer divider
    canvas.stroke_segment(
        ox + 10.0,
        cur_y,
        ox + panel_w - 10.0,
        cur_y,
        0.8,
        Rgba::new(255, 255, 255, 26),
    );

    // 3. Footer quick toggle: Overlay Floating ON / OFF
    let foot_x = ox + 10.0;
    let foot_y = cur_y + 5.0;
    let foot_w = panel_w - 20.0;
    let foot_h = FLYOUT_FOOTER_H - 10.0;
    let foot_bg = if hovered == TrayFlyoutHit::ToggleOverlay {
        Rgba::new(255, 255, 255, 28)
    } else {
        Rgba::new(255, 255, 255, 12)
    };
    canvas.fill_rounded_rect(foot_x, foot_y, foot_w, foot_h, 7.0, foot_bg, None);

    let dot_col = if overlay_visible {
        Rgba::new(52, 211, 153, 255)
    } else {
        Rgba::new(148, 163, 184, 190)
    };
    let foot_cy = foot_y + foot_h * 0.5;
    canvas.fill_circle(foot_x + 12.0, foot_cy, 3.2, dot_col);

    let foot_lbl = if overlay_visible {
        "OVERLAY FLOTTANT: ON"
    } else {
        "OVERLAY FLOTTANT: OFF"
    };
    draw_text_scaled(
        &mut canvas,
        foot_lbl,
        foot_x + 22.0,
        foot_cy - 3.2,
        1.0,
        6.1,
        if overlay_visible {
            Rgba::new(226, 232, 240, 245)
        } else {
            Rgba::new(160, 174, 192, 230)
        },
    );

    canvas
}

#[cfg(target_os = "linux")]
pub mod linux_menu {
    use super::*;
    use crate::config::{AppConfig, OverlayPosition};

    pub const MENU_W: i32 = 228;
    pub const MENU_H: i32 = 230;
    const TRACK_X0: f32 = 20.0;
    const TRACK_X1: f32 = 208.0;
    const SLIDER_Y0: f32 = 16.0;
    const SLIDER_Y1: f32 = 58.0;

    #[derive(Clone, Copy, PartialEq)]
    pub enum MenuHit {
        Slider(f32),
        CyclePosition,
        TogglePercent,
        ToggleDisconnected,
        Refresh,
        Update,
        Quit,
        None,
    }

    pub fn slider_x_to_opacity(local_x: i32, scale: f32) -> f32 {
        let s = scale.clamp(0.5, 4.0);
        let lx = local_x as f32 / s;
        let t = ((lx - TRACK_X0) / (TRACK_X1 - TRACK_X0)).clamp(0.0, 1.0);
        (t * 100.0).round() / 100.0
    }

    pub fn hit_test(local_x: i32, local_y: i32, scale: f32) -> MenuHit {
        let s = scale.clamp(0.5, 4.0);
        let lx = local_x as f32 / s;
        let ly = local_y as f32 / s;
        if lx < 8.0 || lx > (MENU_W as f32 - 8.0) {
            return MenuHit::None;
        }
        if ly >= SLIDER_Y0 && ly <= SLIDER_Y1 {
            return MenuHit::Slider(slider_x_to_opacity(local_x, scale));
        }
        let rows = [
            (66.0, 90.0, MenuHit::CyclePosition),
            (92.0, 116.0, MenuHit::TogglePercent),
            (118.0, 142.0, MenuHit::ToggleDisconnected),
            (144.0, 168.0, MenuHit::Refresh),
            (170.0, 194.0, MenuHit::Update),
            (196.0, 220.0, MenuHit::Quit),
        ];
        for (y0, y1, action) in rows {
            if ly >= y0 && ly <= y1 {
                return action;
            }
        }
        MenuHit::None
    }

    pub fn render_settings_panel(
        cfg: &AppConfig,
        is_dragging_slider: bool,
        scale: f32,
    ) -> Canvas {
        let op = cfg.opacity.clamp(0.0, 1.0);
        let mut canvas = Canvas::new_scaled(MENU_W, MENU_H, scale);
        let ox = 4.0;
        let oy = 4.0;
        let w = (MENU_W - 8) as f32;
        let h = (MENU_H - 8) as f32;

        canvas.fill_rounded_rect(ox, oy + 2.0, w, h, 12.0, Rgba::new(0, 0, 0, 130), None);
        canvas.fill_rounded_rect(
            ox,
            oy,
            w,
            h,
            12.0,
            Rgba::new(15, 19, 28, 242),
            Some((1.0, Rgba::new(255, 255, 255, 40))),
        );

        // Opacity slider header
        let hdr_y = oy + 10.0;
        draw_text_scaled(
            &mut canvas,
            "OPACITE",
            TRACK_X0,
            hdr_y,
            1.1,
            6.6,
            Rgba::new(226, 232, 240, 245),
        );
        let val_str = format!("{:.2}", op);
        let val_w = val_str.len() as f32 * 6.6;
        draw_text_scaled(
            &mut canvas,
            &val_str,
            TRACK_X1 - val_w + 1.5,
            hdr_y,
            1.1,
            6.6,
            Rgba::new(52, 211, 153, 255),
        );

        // Track + fill + knob
        let track_cy = oy + 34.0;
        let track_h = 5.0;
        let track_w = TRACK_X1 - TRACK_X0;
        canvas.fill_rounded_rect(
            TRACK_X0,
            track_cy - track_h * 0.5,
            track_w,
            track_h,
            track_h * 0.5,
            Rgba::new(255, 255, 255, 34),
            None,
        );
        let thumb_x = TRACK_X0 + track_w * op;
        let fill_w = (thumb_x - TRACK_X0).max(0.0);
        if fill_w > 1.0 {
            canvas.fill_rounded_rect(
                TRACK_X0,
                track_cy - track_h * 0.5,
                fill_w,
                track_h,
                track_h * 0.5,
                Rgba::new(52, 211, 153, 235),
                None,
            );
        }
        let knob_r = if is_dragging_slider { 7.4 } else { 6.4 };
        canvas.fill_circle(thumb_x, track_cy, knob_r, Rgba::new(241, 245, 249, 255));
        canvas.stroke_arc(
            thumb_x,
            track_cy,
            knob_r - 0.8,
            1.5,
            0.0,
            360.0,
            Rgba::new(52, 211, 153, 255),
        );

        // Divider
        canvas.stroke_segment(
            ox + 10.0,
            60.0,
            ox + w - 10.0,
            60.0,
            0.8,
            Rgba::new(255, 255, 255, 24),
        );

        let pos_lbl = match cfg.position {
            OverlayPosition::TopRight => "COIN: HAUT-DROITE",
            OverlayPosition::TopLeft => "COIN: HAUT-GAUCHE",
            OverlayPosition::BottomRight => "COIN: BAS-DROITE",
            OverlayPosition::BottomLeft => "COIN: BAS-GAUCHE",
            OverlayPosition::Custom => "COIN: LIBRE",
        };
        let pct_lbl = if cfg.show_percentage {
            "TEXTE %: ON"
        } else {
            "TEXTE %: OFF"
        };
        let off_lbl = if cfg.show_disconnected {
            "HORS-LIGNE: ON"
        } else {
            "HORS-LIGNE: OFF"
        };

        let items: [(f32, &str, Rgba); 6] = [
            (72.0, pos_lbl, Rgba::new(226, 232, 240, 235)),
            (
                98.0,
                pct_lbl,
                if cfg.show_percentage {
                    Rgba::new(52, 211, 153, 245)
                } else {
                    Rgba::new(148, 163, 184, 235)
                },
            ),
            (
                124.0,
                off_lbl,
                if cfg.show_disconnected {
                    Rgba::new(52, 211, 153, 245)
                } else {
                    Rgba::new(148, 163, 184, 235)
                },
            ),
            (150.0, "ACTUALISER", Rgba::new(56, 189, 248, 245)),
            (176.0, "METTRE A JOUR", Rgba::new(52, 211, 153, 245)),
            (202.0, "QUITTER", Rgba::new(248, 113, 113, 245)),
        ];

        for (y, text, col) in items {
            draw_text_scaled(&mut canvas, text, TRACK_X0, y, 1.05, 6.3, col);
        }

        // Apply live preview opacity to the panel (same floor as Windows slider)
        canvas.apply_opacity(op.max(0.14));
        canvas
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bt::EarbudBattery;

    #[test]
    fn renders_tray_icon_and_flyout_hit_targets() {
        let dev = WirelessDevice {
            id: "test:1".into(),
            name: "PRO X 2 LIGHTSPEED".into(),
            kind: DeviceKind::Headset,
            battery_percent: 68,
            is_charging: true,
            is_connected: true,
            details: Some(EarbudBattery {
                left: Some(80),
                right: Some(75),
                case: Some(60),
                left_charging: false,
                right_charging: true,
                case_charging: false,
            }),
            source: "Test",
        };

        let icon_dev = render_tray_icon(Some(&dev), 32);
        assert_eq!(icon_dev.len(), 32 * 32);
        assert!(icon_dev.iter().any(|&p| (p >> 24) > 200));

        let icon_empty = render_tray_icon(None, 32);
        assert_eq!(icon_empty.len(), 32 * 32);
        assert!(icon_empty.iter().any(|&p| (p >> 24) > 200));

        let devs = vec![dev];
        let flyout = render_tray_flyout(&devs, true, TrayFlyoutHit::None, 1.0);
        assert_eq!(flyout.width, FLYOUT_CANVAS_W);
        assert!(flyout.height > 100);

        // Refresh button hit (top right - 1)
        assert_eq!(flyout_hit_test(235, 20, &devs, 1.0), TrayFlyoutHit::Refresh);
        // Settings gear button hit (top right)
        assert_eq!(flyout_hit_test(262, 20, &devs, 1.0), TrayFlyoutHit::Settings);
        // Footer overlay toggle hit
        assert_eq!(
            flyout_hit_test(140, flyout.height - 16, &devs, 1.0),
            TrayFlyoutHit::ToggleOverlay
        );
    }
}
