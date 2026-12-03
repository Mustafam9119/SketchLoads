//! A very small PDF writer: A4 pages with Helvetica text, lines and filled rectangles.
//! Enough for load reports, with no dependencies. Coordinates are points from the top-left corner.

pub const W: f64 = 595.28;
pub const H: f64 = 841.89;

#[derive(Default)]
pub struct Pdf {
    pages: Vec<Vec<u8>>,
}

/// Unicode to the PDF WinAnsi (Windows-1252) byte for the characters reports use.
fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{a0}'..='\u{ff}' => c as u32 as u8,
        '–' => 0x96,
        '—' => 0x97,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        _ => b'?',
    }
}

impl Pdf {
    pub fn new() -> Self {
        Pdf { pages: vec![vec![]] }
    }
    pub fn add_page(&mut self) {
        self.pages.push(vec![]);
    }
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }
    fn cur(&mut self) -> &mut Vec<u8> {
        self.pages.last_mut().unwrap()
    }
    /// Text with its baseline at `y`. `grey` 0 = black, 1 = white.
    pub fn text(&mut self, x: f64, y: f64, size: f64, bold: bool, grey: f64, s: &str) {
        let mut out = format!("BT /F{} {:.1} Tf {:.2} g {:.2} {:.2} Td (", if bold { 2 } else { 1 }, size, grey, x, H - y).into_bytes();
        for c in s.chars() {
            let b = win_ansi(c);
            if b == b'(' || b == b')' || b == b'\\' {
                out.push(b'\\');
            }
            out.push(b);
        }
        out.extend_from_slice(b") Tj ET\n");
        self.cur().extend_from_slice(&out);
    }
    pub fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, width: f64, rgb: (f64, f64, f64)) {
        let s = format!("{:.2} {:.2} {:.2} RG {:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n", rgb.0, rgb.1, rgb.2, width, x1, H - y1, x2, H - y2);
        self.cur().extend_from_slice(s.as_bytes());
    }
    pub fn polyline(&mut self, pts: &[(f64, f64)], width: f64, rgb: (f64, f64, f64)) {
        if pts.len() < 2 {
            return;
        }
        let mut s = format!("{:.2} {:.2} {:.2} RG {:.2} w ", rgb.0, rgb.1, rgb.2, width);
        for (i, p) in pts.iter().enumerate() {
            s += &format!("{:.2} {:.2} {} ", p.0, H - p.1, if i == 0 { "m" } else { "l" });
        }
        s += "S\n";
        self.cur().extend_from_slice(s.as_bytes());
    }
    pub fn rect_fill(&mut self, x: f64, y: f64, w: f64, h: f64, rgb: (f64, f64, f64)) {
        let s = format!("{:.2} {:.2} {:.2} rg {:.2} {:.2} {:.2} {:.2} re f\n", rgb.0, rgb.1, rgb.2, x, H - y - h, w, h);
        self.cur().extend_from_slice(s.as_bytes());
    }

    pub fn finish(self) -> Vec<u8> {
        let n = self.pages.len();
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets: Vec<usize> = vec![];
        let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        // 1 catalog, 2 pages, 3 and 4 fonts, then a page and its content for each page
        obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
        let kids: String = (0..n).map(|i| format!("{} 0 R ", 5 + 2 * i)).collect();
        obj(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.trim_end(), n).as_bytes());
        obj(&mut out, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
        obj(&mut out, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
        for (i, content) in self.pages.iter().enumerate() {
            obj(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W:.2} {H:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", 6 + 2 * i).as_bytes());
            let mut body = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            body.extend_from_slice(content);
            body.extend_from_slice(b"endstream");
            obj(&mut out, &body);
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
        for o in &offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", offsets.len() + 1, xref).as_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structure_and_offsets() {
        let mut p = Pdf::new();
        p.text(50.0, 60.0, 12.0, true, 0.0, "Room (1) 24 °C · 80 m²");
        p.line(50.0, 70.0, 300.0, 70.0, 0.5, (0.0, 0.0, 0.0));
        p.add_page();
        p.rect_fill(50.0, 50.0, 100.0, 20.0, (0.9, 0.9, 0.9));
        assert_eq!(p.page_count(), 2);
        let b = p.finish();
        assert!(b.starts_with(b"%PDF-1.4") && b.ends_with(b"%%EOF\n"));
        // the cross-reference table must point at each "n 0 obj"
        let s = String::from_utf8_lossy(&b).to_string();
        let find = |pat: &str| b.windows(pat.len()).position(|w| w == pat.as_bytes()).unwrap();
        let xref = find("xref\n");
        assert!(s.ends_with(&format!("startxref\n{xref}\n%%EOF\n")));
        let table = &b[xref..];
        for n in 1..=8usize {
            let off = find(&format!("\n{n} 0 obj\n")) + 1;
            let entry = format!("{:010} 00000 n ", off);
            assert!(table.windows(entry.len()).any(|w| w == entry.as_bytes()), "object {n}");
        }
        // brackets are escaped and the degree sign is one WinAnsi byte
        assert!(b.windows(11).any(|w| w == b"Room \\(1\\) "));
        assert!(b.windows(4).any(|w| w == [b'2', b'4', b' ', 0xB0]));
    }
}
