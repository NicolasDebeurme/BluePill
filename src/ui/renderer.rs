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
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u32; (width * height) as usize],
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

    /// Anti-aliased SDF rounded rectangle fill + optional 1px border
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

/// High-contrast 5x7 pixel font for digits '0'-'9', '%', '-', '+'
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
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
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        _ => [0; 7],
    }
}

pub fn draw_text_small(canvas: &mut Canvas, text: &str, mut x: f32, y: f32, color: Rgba) {
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    canvas.fill_circle(x + rx as f32 * 1.35, y + ry as f32 * 1.35, 0.72, color);
                }
            }
        }
        x += 8.2;
    }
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

/// Width of the right-side quick menu button (`⋮`) on the pill
pub const MENU_BUTTON_WIDTH: f32 = 22.0;

/// Renders the complete BluePill HUD overlay into a Premultiplied ARGB Canvas
pub fn render_pill_overlay(
    devices: &[WirelessDevice],
    show_percentage: bool,
    is_hovered: bool,
    lock_clickthrough: bool,
) -> Canvas {
    let item_width = if show_percentage { 84.0 } else { 52.0 };
    let pad_left = 12.0;
    let pad_right = if lock_clickthrough { 12.0 } else { MENU_BUTTON_WIDTH + 6.0 };
    let count = devices.len().max(1);
    let pill_w = pad_left + (count as f32) * item_width + pad_right;
    let pill_h = 36.0;

    let canvas_w = (pill_w + 8.0) as i32;
    let canvas_h = (pill_h + 8.0) as i32;
    let mut canvas = Canvas::new(canvas_w, canvas_h);

    let ox = 4.0;
    let oy = 4.0;

    // 1. Subtle outer shadow
    canvas.fill_rounded_rect(
        ox,
        oy + 1.5,
        pill_w,
        pill_h,
        pill_h * 0.5,
        Rgba::new(0, 0, 0, 95),
        None,
    );

    // 2. Dark glass pill background + subtle border (illuminated on mouse hover)
    let bg = if is_hovered {
        Rgba::new(22, 27, 38, 238)
    } else {
        Rgba::new(15, 18, 26, 224)
    };
    let border_col = if is_hovered {
        Rgba::new(56, 189, 248, 195) // Soft sky-blue glow when mouse hovers over the pill
    } else {
        Rgba::new(255, 255, 255, 42)
    };

    canvas.fill_rounded_rect(
        ox,
        oy,
        pill_w,
        pill_h,
        pill_h * 0.5,
        bg,
        Some((1.2, border_col)),
    );

    let cy = oy + pill_h * 0.5;

    // 3. Draw the discrete 3-dot quick-menu button (`⋮`) on the right side of the pill
    if !lock_clickthrough {
        let sep_x = ox + pill_w - MENU_BUTTON_WIDTH - 2.0;
        canvas.stroke_segment(
            sep_x,
            oy + 9.0,
            sep_x,
            oy + pill_h - 9.0,
            1.0,
            Rgba::new(255, 255, 255, if is_hovered { 45 } else { 22 }),
        );

        let dots_cx = ox + pill_w - MENU_BUTTON_WIDTH * 0.5 - 1.0;
        let dot_col = if is_hovered {
            Rgba::new(56, 189, 248, 245)
        } else {
            Rgba::new(148, 163, 184, 175)
        };
        for dy in [-5.0f32, 0.0, 5.0] {
            canvas.fill_circle(dots_cx, cy + dy, 1.35, dot_col);
        }
    }

    if devices.is_empty() {
        draw_device_icon(
            &mut canvas,
            DeviceKind::Generic,
            ox + 20.0,
            cy,
            Rgba::new(148, 163, 184, 190),
        );
        draw_text_small(
            &mut canvas,
            "--%",
            ox + 34.0,
            oy + 14.0,
            Rgba::new(148, 163, 184, 190),
        );
        return canvas;
    }

    for (i, dev) in devices.iter().enumerate() {
        let slot_x = ox + pad_left + (i as f32) * item_width;

        // Subtle separator between multiple devices
        if i > 0 {
            canvas.stroke_segment(
                slot_x - 5.0,
                oy + 9.0,
                slot_x - 5.0,
                oy + pill_h - 9.0,
                1.0,
                Rgba::new(255, 255, 255, 24),
            );
        }

        let b_col = battery_color(dev.battery_percent, dev.is_connected);
        let icon_col = if dev.is_connected {
            Rgba::new(241, 245, 249, 245)
        } else {
            Rgba::new(148, 163, 184, 155)
        };

        // 1. Device vector icon encircled by battery progress ring
        let ring_cx = slot_x + 14.0;
        let ring_cy = cy;
        let ring_r = 12.2;

        // Track ring
        canvas.stroke_arc(
            ring_cx,
            ring_cy,
            ring_r,
            2.1,
            0.0,
            360.0,
            Rgba::new(255, 255, 255, 28),
        );

        // Battery level ring arc (clockwise from top)
        if dev.battery_percent > 0 {
            let sweep = ((dev.battery_percent.min(100) as f32) / 100.0) * 359.9;
            canvas.stroke_arc(ring_cx, ring_cy, ring_r, 2.2, 0.0, sweep, b_col);
        }

        // Vector pictogram inside the ring
        draw_device_icon(&mut canvas, dev.kind, ring_cx, ring_cy, icon_col);

        // Small charging dot or disconnected indicator
        if dev.is_charging {
            canvas.fill_circle(ring_cx + 9.5, ring_cy - 9.5, 2.8, Rgba::new(56, 189, 248, 255));
        }

        // 2. Percentage text + mini battery bar if enabled
        if show_percentage {
            let text_str = if !dev.is_connected && dev.battery_percent == 0 {
                "OFF".to_string()
            } else {
                format!("{}%", dev.battery_percent)
            };
            let text_x = slot_x + 32.0;
            let text_col = if dev.is_connected {
                Rgba::new(241, 245, 249, 240)
            } else {
                Rgba::new(148, 163, 184, 160)
            };
            draw_text_small(&mut canvas, &text_str, text_x, cy - 6.5, text_col);

            // Mini sleek horizontal battery bar underneath the percentage text
            let bar_w = 34.0;
            let bar_h = 3.2;
            let bar_x = text_x;
            let bar_y = cy + 5.5;
            canvas.fill_rounded_rect(
                bar_x,
                bar_y,
                bar_w,
                bar_h,
                1.6,
                Rgba::new(255, 255, 255, 30),
                None,
            );
            let fill_w = (bar_w * (dev.battery_percent.min(100) as f32 / 100.0)).max(2.5);
            if dev.battery_percent > 0 {
                canvas.fill_rounded_rect(bar_x, bar_y, fill_w, bar_h, 1.6, b_col, None);
            }
        }
    }

    canvas
}
