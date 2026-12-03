//! Drawing underlays (PDF / image plans): the record and its scale maths.
//!
//! Copied from SketchFlow's `sketchflow-core::drawing` (v1.2.4), without the parts tied to
//! SketchFlow's project model, so drawings behave exactly as in SketchFlow:
//! `src` (data URL of a JPEG/PNG), `x`,`y` = world position of the image's top-left corner (m),
//! `scale` = metres per image pixel, `opacity`, `tone` ("colour"/"grey"/"halftone"), `hidden`, `name`,
//! `ratio` (1:N), `pt` (PDF points per pixel) or `dpi` (images), `page`. New drawings sit with
//! their bottom-left corner on 0,0.

pub const PT_M: f64 = 0.0254 / 72.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Bg {
    pub src: Option<String>,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub opacity: f64,
    pub tone: String,
    pub hidden: bool,
    pub name: String,
    pub ratio: Option<f64>,
    pub pt: Option<f64>,
    pub dpi: Option<f64>,
    pub page: Option<f64>,
}

impl Bg {
    /// Size of the drawing in metres, for an image of `w_px` × `h_px` pixels.
    pub fn size_m(&self, w_px: f64, h_px: f64) -> (f64, f64) {
        (w_px * self.scale, h_px * self.scale)
    }
    /// Moves the drawing by (dx, dy) metres.
    pub fn shift(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
    }
    /// A new underlay with its bottom-left corner on 0,0. `mpp` = metres per pixel.
    pub fn new_at_origin(src: String, name: &str, h_px: f64, mpp: f64, opacity: f64) -> Bg {
        Bg {
            src: Some(src),
            x: 0.0,
            y: h_px * mpp,
            scale: mpp,
            opacity,
            tone: "colour".into(),
            hidden: false,
            name: name.into(),
            ratio: None,
            pt: None,
            dpi: None,
            page: None,
        }
    }
    /// Metres per pixel for a PDF page rendered at `k` pixels per point and drawn at 1:`ratio`.
    pub fn pdf_mpp(ratio: f64, k: f64) -> f64 {
        ratio * PT_M / k
    }
    pub fn image_mpp(ratio: f64, dpi: f64) -> f64 {
        ratio * 0.0254 / dpi
    }
    /// Two points picked on the plan are really `real` metres apart: rescale about the first point.
    pub fn calibrate(&mut self, p1: (f64, f64), p2: (f64, f64), real: f64) -> bool {
        let dw = ((p2.0 - p1.0).powi(2) + (p2.1 - p1.1).powi(2)).sqrt();
        if !(dw > 0.0 && real > 0.0) {
            return false;
        }
        let k = real / dw;
        self.x = p1.0 + (self.x - p1.0) * k;
        self.y = p1.1 + (self.y - p1.1) * k;
        self.scale *= k;
        true
    }
    /// Apply a 1:N drawing scale (keeps the top-left corner in place).
    pub fn set_ratio(&mut self, n: f64) -> bool {
        let k = if let Some(pt) = self.pt {
            n * PT_M * pt
        } else if let Some(dpi) = self.dpi {
            n * 0.0254 / dpi
        } else {
            return false;
        };
        if !(n > 0.0) {
            return false;
        }
        self.scale = k;
        self.ratio = Some(n);
        true
    }
    pub fn current_ratio(&self) -> Option<f64> {
        if let Some(r) = self.ratio {
            return Some(r);
        }
        let unit = if let Some(pt) = self.pt {
            PT_M * pt
        } else {
            0.0254 / self.dpi?
        };
        Some((self.scale / unit * 100.0).round() / 100.0)
    }
}

// ---------------------------------------------------------------- base64 / data URLs
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut v = [255u8; 256];
    for (i, c) in B64.iter().enumerate() {
        v[*c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut buf = 0u32;
    let mut bits = 0;
    for ch in s.bytes() {
        if ch == b'=' || ch.is_ascii_whitespace() {
            continue;
        }
        let d = v[ch as usize];
        if d == 255 {
            return None;
        }
        buf = (buf << 6) | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}
pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{};base64,{}", mime, base64_encode(bytes))
}
/// (mime, bytes) of a `data:` URL
pub fn decode_data_url(u: &str) -> Option<(String, Vec<u8>)> {
    let rest = u.strip_prefix("data:")?;
    let (head, data) = rest.split_once(',')?;
    let mime = head.split(';').next().unwrap_or("").to_string();
    Some((mime, base64_decode(data)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_round_trip() {
        for s in ["", "a", "ab", "abc", "SketchLoads"] {
            let u = data_url("text/plain", s.as_bytes());
            assert_eq!(decode_data_url(&u).unwrap().1, s.as_bytes());
        }
    }
    #[test]
    fn ratio_from_pdf_scale() {
        let mut bg = Bg::new_at_origin(String::new(), "p", 100.0, Bg::pdf_mpp(100.0, 2.0), 0.5);
        bg.pt = Some(0.5);
        assert_eq!(bg.current_ratio(), Some(100.0));
        assert!(bg.set_ratio(50.0));
        assert!((bg.scale - Bg::pdf_mpp(50.0, 2.0)).abs() < 1e-15);
    }
}
