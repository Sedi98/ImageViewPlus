//! A PDF whose pages are each one JPEG picture (ISO 32000, `DCTDecode`).

use std::io::Write as _;

use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use iv_core::{Error, PixelBuffer, PixelFormat, Result};

const QUALITY: u8 = 92;

pub struct PdfPage<'a> {
    pub width_pt: f32,
    pub height_pt: f32,
    /// Covers the whole page; alpha is ignored. Pages given the same buffer share it in the file.
    pub image: &'a PixelBuffer,
}

/// Objects are written in the order of their numbers, from 1.
struct Objects {
    out: Vec<u8>,
    offsets: Vec<usize>,
}

impl Objects {
    fn add(&mut self, dictionary: &str, stream: Option<&[u8]>) {
        self.offsets.push(self.out.len());
        let number = self.offsets.len();
        // writing to a Vec cannot fail
        let _ = writeln!(self.out, "{number} 0 obj");
        match stream {
            None => {
                let _ = writeln!(self.out, "<< {dictionary} >>");
            }
            Some(bytes) => {
                let _ = write!(self.out, "<< {dictionary} /Length {} >>\nstream\n", bytes.len());
                self.out.extend_from_slice(bytes);
                self.out.extend_from_slice(b"\nendstream\n");
            }
        }
        self.out.extend_from_slice(b"endobj\n");
    }
}

fn jpeg(image: &PixelBuffer) -> Result<Vec<u8>> {
    if image.format() != PixelFormat::Rgba8 {
        return Err(Error::Other("a PDF page needs an 8-bit picture".into()));
    }
    let rgb: Vec<u8> = image.data().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, QUALITY)
        .encode(&rgb, image.width(), image.height(), ExtendedColorType::Rgb8)
        .map_err(|e| Error::Other(format!("cannot compress a page: {e}")))?;
    Ok(out)
}

pub fn write_pdf(pages: &[PdfPage<'_>]) -> Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(Error::Other("a PDF needs at least one page".into()));
    }
    let sound = |v: f32| v.is_finite() && v > 0.0;
    if !pages.iter().all(|p| sound(p.width_pt) && sound(p.height_pt)) {
        return Err(Error::Other("a PDF page needs a size".into()));
    }
    let mut pictures: Vec<&PixelBuffer> = Vec::new();
    let used: Vec<usize> = pages
        .iter()
        .map(|page| {
            pictures.iter().position(|p| std::ptr::eq(*p, page.image)).unwrap_or_else(|| {
                pictures.push(page.image);
                pictures.len() - 1
            })
        })
        .collect();

    // 1 catalog, 2 page tree, then the pictures, then a page and its contents for each page
    let first_picture = 3;
    let first_page = first_picture + pictures.len();
    let mut pdf = Objects { out: b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec(), offsets: Vec::new() };
    pdf.add("/Type /Catalog /Pages 2 0 R", None);
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", first_page + 2 * i)).collect();
    pdf.add(&format!("/Type /Pages /Kids [{}] /Count {}", kids.join(" "), pages.len()), None);
    for picture in &pictures {
        let dictionary = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            picture.width(),
            picture.height()
        );
        pdf.add(&dictionary, Some(&jpeg(picture)?));
    }
    for (i, (page, picture)) in pages.iter().zip(used).enumerate() {
        let (w, h) = (page.width_pt, page.height_pt);
        pdf.add(
            &format!(
                "/Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.3} {h:.3}] /Resources << /XObject << /Im {} 0 R >> >> /Contents {} 0 R",
                first_picture + picture,
                first_page + 2 * i + 1
            ),
            None,
        );
        pdf.add("", Some(format!("q {w:.3} 0 0 {h:.3} 0 0 cm /Im Do Q").as_bytes()));
    }

    let Objects { mut out, offsets } = pdf;
    let table = out.len();
    let size = offsets.len() + 1;
    let _ = write!(out, "xref\n0 {size}\n0000000000 65535 f \n");
    for offset in offsets {
        let _ = writeln!(out, "{offset:010} 00000 n ");
    }
    let _ = write!(out, "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(value: u8) -> PixelBuffer {
        PixelBuffer::new(8, 4, PixelFormat::Rgba8, vec![value; 8 * 4 * 4]).unwrap()
    }

    fn find(hay: &[u8], needle: &str) -> Vec<usize> {
        hay.windows(needle.len()).enumerate().filter(|(_, w)| *w == needle.as_bytes()).map(|(i, _)| i).collect()
    }

    #[test]
    fn header_pages_media_box_and_a_shared_picture() {
        let (a, b) = (picture(10), picture(200));
        let page = |image| PdfPage { width_pt: 595.276, height_pt: 841.89, image };
        let pdf = write_pdf(&[page(&a), page(&a), page(&b)]).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4\n") && pdf.ends_with(b"%%EOF\n"));
        assert_eq!(find(&pdf, "/Count 3").len(), 1);
        assert_eq!(find(&pdf, "/MediaBox [0 0 595.276 841.890]").len(), 3);
        assert_eq!(find(&pdf, "/Subtype /Image").len(), 2);
        assert_eq!(find(&pdf, "/Filter /DCTDecode").len(), 2);
    }

    #[test]
    fn every_xref_entry_points_at_its_object() {
        let image = picture(128);
        let pdf = write_pdf(&[PdfPage { width_pt: 100.0, height_pt: 50.0, image: &image }]).unwrap();
        let table = *find(&pdf, "\nxref\n").last().unwrap() + 1;
        let text = std::str::from_utf8(&pdf[table..]).unwrap();
        let start: usize = text.split("startxref\n").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
        assert_eq!(start, table);
        let entries: Vec<&str> = text.lines().skip(3).take_while(|l| l.ends_with(" n ")).collect();
        assert_eq!(entries.len(), 5);
        for (i, entry) in entries.iter().enumerate() {
            assert_eq!(entry.len(), 19, "20 bytes with the newline");
            let at: usize = entry[..10].parse().unwrap();
            assert!(pdf[at..].starts_with(format!("{} 0 obj\n", i + 1).as_bytes()), "object {}", i + 1);
        }
    }

    #[test]
    fn nothing_or_nonsense_is_an_error() {
        assert!(write_pdf(&[]).is_err());
        let image = picture(0);
        assert!(write_pdf(&[PdfPage { width_pt: 0.0, height_pt: 10.0, image: &image }]).is_err());
        let float = PixelBuffer::new(1, 1, PixelFormat::Rgba32F, vec![0; 16]).unwrap();
        assert!(write_pdf(&[PdfPage { width_pt: 10.0, height_pt: 10.0, image: &float }]).is_err());
    }
}
