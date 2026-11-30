//! Font rendering and pixel helpers for the in-game overlays (`panel.rs`, `menu.rs`).
//!
//! Renders Unicode (including Simplified Chinese) and ASCII text via Windows GDI
//! (`Microsoft YaHei UI` / `Microsoft YaHei`) with cached per-character grayscale
//! alpha bitmaps, falling back to a built-in 5x7 ASCII bitmap font if GDI is
//! unavailable.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Dxgi::Common::*;

/// Pixel size `(cell_w, cell_h)` of one half-width column at UI `scale` (`(height / 540).max(1)`).
/// A full-width CJK character occupies two columns (`2 * cell_w == cell_h`, an exact square):
/// - 720p (`scale = 1`): 8x16 half-width, 16x16 CJK
/// - 1080p/1440p (`scale = 2`): 12x24 half-width, 24x24 CJK
/// - 1620p (`scale = 3`): 16x32 half-width, 32x32 CJK
/// - 2160p (`scale = 4`): 20x40 half-width, 40x40 CJK
pub(super) const fn cell_px(scale: u32) -> (u32, u32) {
    let h = 8 + 8 * scale;
    (h / 2, h)
}

/// Box border padding in pixels at UI `scale`.
pub(super) const fn rim_px(scale: u32) -> u32 {
    4 * scale
}

/// Display column width of a single Unicode scalar value: `2` for CJK / fullwidth
/// characters, `1` for ASCII and narrow characters.
pub(super) fn char_width(c: char) -> u32 {
    let cp = c as u32;
    let wide = matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD
    );
    if wide { 2 } else { 1 }
}

/// Total display column width of `s`.
pub(super) fn display_width(s: &str) -> usize {
    s.chars().map(|c| char_width(c) as usize).sum()
}

/// Right-pads `s` with ASCII spaces to at least `cols` display columns.
pub(super) fn pad_to_cols(s: &str, cols: usize) -> String {
    let w = display_width(s);
    if w >= cols {
        s.to_owned()
    } else {
        let mut out = String::with_capacity(s.len() + (cols - w));
        out.push_str(s);
        for _ in 0..(cols - w) {
            out.push(' ');
        }
        out
    }
}

/// Truncates `s` on character boundaries so its display width is at most `max_cols`.
pub(super) fn truncate_to_cols(s: &str, max_cols: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for c in s.chars() {
        let w = char_width(c) as usize;
        if used + w > max_cols {
            break;
        }
        out.push(c);
        used += w;
    }
    out
}

/// Built-in 5x7 ASCII dot glyph (fallback and unit test reference).
#[rustfmt::skip]
#[allow(unreachable_patterns, clippy::match_overlapping_arm)]
pub(super) const fn glyph(c: u8) -> [u8; 7] {
    match c {
        b'0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        b'1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        b'3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        b'4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        b'5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        b'6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        b'7' => [0b11111, 0b00001, 0b00010, 0b00010, 0b00100, 0b00100, 0b00100],
        b'8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        b'9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        b'A' => [0b00100, 0b01010, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001],
        b'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        b'C' => [0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111],
        b'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        b'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        b'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        b'G' => [0b01111, 0b10000, 0b10000, 0b10011, 0b10001, 0b10001, 0b01111],
        b'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        b'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        b'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        b'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        b'N' => [0b10001, 0b11001, 0b11001, 0b10101, 0b10011, 0b10011, 0b10001],
        b'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        b'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        b'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        b'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        b'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        b'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        b'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        b'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        b'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        b'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        b'.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        b'/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        b'%' => [0b11000, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b00011],
        b'-' => [0, 0, 0, 0b11111, 0, 0, 0],
        b'>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
        b'<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        b'*' => [0, 0b00100, 0b10101, 0b01110, 0b10101, 0b00100, 0],
        b':' => [0, 0b01100, 0b01100, 0, 0b01100, 0b01100, 0],
        b'_' => [0, 0, 0, 0, 0, 0, 0b11111],
        b'=' => [0, 0, 0b11111, 0, 0b11111, 0, 0],
        b'(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        b')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        b'+' => [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0],
        b',' => [0, 0, 0, 0, 0b01100, 0b00100, 0b01000],
        b'!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        b'?' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0, 0b00100],
        b' ' => [0; 7],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}

/// The bytes of a black and a white pixel of a swap chain's format.
pub(super) fn colours(format: DXGI_FORMAT) -> Option<[&'static [u8]; 2]> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => [&[0, 0, 0, 0xFF], &[0xFF; 4]],
        DXGI_FORMAT_R10G10B10A2_UNORM => [&[0, 0, 0, 0xC0], &[0xFF; 4]],
        // Halves of 0 and 1.
        DXGI_FORMAT_R16G16B16A16_FLOAT => [
            &[0, 0, 0, 0, 0, 0, 0, 0x3C],
            &[0, 0x3C, 0, 0x3C, 0, 0x3C, 0, 0x3C],
        ],
        _ => return None,
    })
}

/// Converts a normalized `[0.0, 1.0]` value to IEEE 754 binary16 (half-float).
fn f32_to_f16(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    if v >= 1.0 {
        return 0x3C00;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = (bits >> 13) & 0x3FF;
    if exp <= 0 {
        if exp < -10 {
            return 0;
        }
        let m = (mant | 0x400) >> (1 - exp);
        m as u16
    } else {
        ((exp as u16) << 10) | (mant as u16)
    }
}

/// Encodes grayscale luminance `alpha` (`0` = black, `255` = white) into `out` for `format`.
#[inline]
pub(super) fn write_shade(format: DXGI_FORMAT, alpha: u8, dst: &mut [u8]) {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => {
            dst[0] = alpha;
            dst[1] = alpha;
            dst[2] = alpha;
            dst[3] = 0xFF;
        }
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let v = (u32::from(alpha) * 1023 + 127) / 255;
            let px = (3u32 << 30) | (v << 20) | (v << 10) | v;
            dst[..4].copy_from_slice(&px.to_le_bytes());
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            let h = f32_to_f16(f32::from(alpha) / 255.0).to_le_bytes();
            dst[0..2].copy_from_slice(&h);
            dst[2..4].copy_from_slice(&h);
            dst[4..6].copy_from_slice(&h);
            dst[6..8].copy_from_slice(&0x3C00u16.to_le_bytes());
        }
        _ => {}
    }
}

/// Cached grayscale alpha bitmap for one character at a specific pixel height.
struct RasterGlyph {
    w: u32,
    h: u32,
    alpha: Vec<u8>,
}

fn glyph_cache() -> &'static Mutex<HashMap<(u32, char), RasterGlyph>> {
    static CACHE: OnceLock<Mutex<HashMap<(u32, char), RasterGlyph>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Rasterizes `ch` into a `w x h` grayscale alpha bitmap using Windows GDI.
/// Uses `Microsoft YaHei UI` (present on Windows 10/11) with grayscale anti-aliasing.
#[cfg(windows)]
fn rasterize_gdi(ch: char, w: u32, h: u32) -> Option<RasterGlyph> {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::PCWSTR;

    if ch == ' ' {
        return Some(RasterGlyph { w, h, alpha: vec![0; (w * h) as usize] });
    }
    // SAFETY: self-contained GDI memory DC and DIB section, created and released in this scope.
    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = -(h as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(hbmp) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            return None;
        };
        if bits.is_null() {
            let _ = DeleteObject(hbmp.into());
            let _ = DeleteDC(hdc);
            return None;
        }
        let old_bmp = SelectObject(hdc, hbmp.into());

        // Clear to black.
        let total = (w * h) as usize;
        std::ptr::write_bytes(bits.cast::<u8>(), 0, total * 4);

        // Choose font height slightly smaller than cell height for clean vertical spacing.
        let font_h = ((h * 7) / 8).max(12) as i32;
        let face: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
        let hfont = CreateFontW(
            -font_h,
            0,
            0,
            0,
            FW_MEDIUM.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face.as_ptr()),
        );
        let old_font = if !hfont.is_invalid() {
            SelectObject(hdc, hfont.into())
        } else {
            HGDIOBJ::default()
        };

        let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));
        let _ = SetBkColor(hdc, COLORREF(0x0000_0000));
        let _ = SetBkMode(hdc, TRANSPARENT);

        let mut buf = [0u16; 2];
        let slice = ch.encode_utf16(&mut buf);
        let mut rect = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        let _ = DrawTextW(
            hdc,
            slice,
            &mut rect,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP,
        );
        let _ = GdiFlush();

        let raw = std::slice::from_raw_parts(bits.cast::<u8>(), total * 4);
        let mut alpha = Vec::with_capacity(total);
        for px in raw.chunks_exact(4) {
            // Grayscale anti-aliased white on black: R, G, B are equal.
            alpha.push(px[1]);
        }

        if !hfont.is_invalid() {
            SelectObject(hdc, old_font);
            let _ = DeleteObject(hfont.into());
        }
        SelectObject(hdc, old_bmp);
        let _ = DeleteObject(hbmp.into());
        let _ = DeleteDC(hdc);

        Some(RasterGlyph { w, h, alpha })
    }
}

/// Fallback rasterizer using the 5x7 dot bitmap scaled into `w x h`.
fn rasterize_fallback(ch: char, w: u32, h: u32) -> RasterGlyph {
    let mut alpha = vec![0u8; (w * h) as usize];
    let bits = if ch.is_ascii() {
        glyph((ch as u8).to_ascii_uppercase())
    } else {
        glyph(b'#')
    };
    for y in 0..h {
        let gy = ((y * 7) / h).min(6) as usize;
        for x in 0..w {
            let gx = ((x * 5) / w).min(4);
            if (bits[gy] >> (4 - gx)) & 1 != 0 {
                alpha[(y * w + x) as usize] = 255;
            }
        }
    }
    RasterGlyph { w, h, alpha }
}

/// Blits a filled selection arrow `▶` into `(x0, y0)` of size `(cw, ch)`.
fn draw_selection_arrow(
    out: &mut [u8],
    pitch: usize,
    format: DXGI_FORMAT,
    bytes: usize,
    x0: u32,
    y0: u32,
    cw: u32,
    ch: u32,
) {
    let margin_y = (ch / 4).max(2);
    let top = margin_y;
    let bot = ch.saturating_sub(margin_y).max(top + 1);
    let mid = (top + bot) / 2;
    let half = (mid - top).max(1);
    let arrow_w = (cw * 3 / 4).max(3);
    let left = (cw - arrow_w) / 2;
    for dy in top..bot {
        let dist = dy.abs_diff(mid);
        let span = arrow_w.saturating_sub((dist * arrow_w) / half).max(1);
        let row_off = (y0 + dy) as usize * pitch;
        for dx in 0..span {
            let at = row_off + (x0 + left + dx) as usize * bytes;
            if at + bytes <= out.len() {
                write_shade(format, 255, &mut out[at..at + bytes]);
            }
        }
    }
}

/// Draws a single line of UTF-8 text into pixel buffer `out` (row stride `pitch`)
/// starting at pixel `(x0, y0)`, clipped to `max_cols` half-width columns.
/// When `selection_arrow` is true, a leading `>` at column 0 is drawn as a filled triangle.
pub(super) fn draw_text_line(
    out: &mut [u8],
    pitch: usize,
    format: DXGI_FORMAT,
    x0: u32,
    y0: u32,
    max_cols: u32,
    scale: u32,
    line: &str,
    selection_arrow: bool,
) {
    let Some(c) = colours(format) else { return };
    let bytes = c[0].len();
    let (cw, ch) = cell_px(scale);

    let mut chars = line.chars().peekable();
    let mut col = 0u32;

    if selection_arrow && chars.peek() == Some(&'>') {
        chars.next();
        if max_cols >= 1 {
            draw_selection_arrow(out, pitch, format, bytes, x0, y0, cw, ch);
        }
        col = 1;
    }

    let mut cache = glyph_cache().lock().unwrap_or_else(|e| e.into_inner());
    for ch_val in chars {
        let cols = char_width(ch_val);
        if col + cols > max_cols {
            break;
        }
        let gw = cols * cw;
        let glyph_bm = cache.entry((ch, ch_val)).or_insert_with(|| {
            #[cfg(windows)]
            if let Some(g) = rasterize_gdi(ch_val, gw, ch) {
                return g;
            }
            rasterize_fallback(ch_val, gw, ch)
        });
        let px_x = x0 + col * cw;
        for dy in 0..glyph_bm.h {
            let row_off = (y0 + dy) as usize * pitch;
            let src_off = (dy * glyph_bm.w) as usize;
            for dx in 0..glyph_bm.w {
                let a = glyph_bm.alpha[src_off + dx as usize];
                if a == 0 {
                    continue;
                }
                let at = row_off + (px_x + dx) as usize * bytes;
                if at + bytes <= out.len() {
                    write_shade(format, a, &mut out[at..at + bytes]);
                }
            }
        }
        col += cols;
    }
}

/// Fills a pixel buffer of `height` rows (`pitch` bytes each) with opaque black pixels of `format`.
pub(super) fn fill_black(format: DXGI_FORMAT, pitch: usize, width: u32, height: u32) -> Vec<u8> {
    let Some(c) = colours(format) else {
        return vec![0; pitch * height as usize];
    };
    let black = c[0];
    let bytes = black.len();
    let mut out = vec![0u8; pitch * height as usize];
    if height == 0 || width == 0 {
        return out;
    }
    for x in 0..width as usize {
        let at = x * bytes;
        out[at..at + bytes].copy_from_slice(black);
    }
    for y in 1..height as usize {
        out.copy_within(0..pitch, y * pitch);
    }
    out
}
