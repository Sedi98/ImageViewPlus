//! The two changes an EXIF block (a TIFF stream) needs when new pixels are put beside it.
//! Edits are in place, so every other offset in the block stays valid. A block we cannot read
//! is left as it is.

const EXIF_IFD: u16 = 0x8769;
const COLOR_SPACE: u16 = 0xA001;
const THUMB_OFFSET: u16 = 0x0201;
const THUMB_LENGTH: u16 = 0x0202;

/// Cut the embedded thumbnail (IFD1) and erase its bytes. It shows the picture as it was, with
/// whatever a crop was meant to remove.
pub(crate) fn drop_thumbnail(tiff: &mut [u8]) {
    let Some(t) = Tiff::of(tiff) else { return };
    let Some(ifd0) = t.u32(tiff, 4) else { return };
    let Some(count) = t.u16(tiff, ifd0) else { return };
    let link = ifd0 + 2 + 12 * usize::from(count);
    let Some(ifd1) = t.u32(tiff, link).filter(|n| *n != 0) else { return };
    let find = |tag| t.entry(tiff, ifd1, tag).and_then(|at| t.u32(tiff, at + 8));
    if let (Some(start), Some(len)) = (find(THUMB_OFFSET), find(THUMB_LENGTH))
        && let Some(thumbnail) = tiff.get_mut(start..start.saturating_add(len))
    {
        thumbnail.fill(0);
    }
    if let Some(next) = tiff.get_mut(link..link + 4) {
        next.fill(0);
    }
}

/// Say that the pixels are sRGB: they were converted from the profile they came with.
pub(crate) fn mark_srgb(tiff: &mut [u8]) {
    let Some(t) = Tiff::of(tiff) else { return };
    let Some(ifd0) = t.u32(tiff, 4) else { return };
    let Some(sub) = t.entry(tiff, ifd0, EXIF_IFD).and_then(|at| t.u32(tiff, at + 8)) else { return };
    let Some(at) = t.entry(tiff, sub, COLOR_SPACE) else { return };
    let one = if t.big { 1u16.to_be_bytes() } else { 1u16.to_le_bytes() };
    if let Some(value) = tiff.get_mut(at + 8..at + 10) {
        value.copy_from_slice(&one);
    }
}

const GPS_IFD: u16 = 0x8825;
const INTEROP_IFD: u16 = 0xA005;
const MAKER_NOTE: u16 = 0x927C;
const SUB_IFDS: u16 = 0x014A;
const STRIP_OFFSETS: u16 = 0x0111;
const STRIP_LENGTHS: u16 = 0x0117;

/// The block written out again with its main, EXIF, GPS and interoperability directories only,
/// and without the maker note: camera files can carry far more than a JPEG has room for. `None`
/// for a block we cannot read.
pub(crate) fn compact(tiff: &[u8]) -> Option<Vec<u8>> {
    let t = Tiff::of(tiff)?;
    let mut out = tiff.get(..4)?.to_vec();
    out.extend_from_slice(&t.put32(8));
    t.copy_directory(tiff, t.u32(tiff, 4)?, &mut out, 0)?;
    Some(out)
}

#[derive(Clone, Copy)]
struct Tiff {
    big: bool,
}

impl Tiff {
    fn of(data: &[u8]) -> Option<Self> {
        match data.get(..4)? {
            b"II*\0" => Some(Self { big: false }),
            b"MM\0*" => Some(Self { big: true }),
            _ => None,
        }
    }

    fn u16(self, data: &[u8], at: usize) -> Option<u16> {
        let b = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
    }

    fn put16(self, v: u16) -> [u8; 2] {
        if self.big { v.to_be_bytes() } else { v.to_le_bytes() }
    }

    fn put32(self, v: u32) -> [u8; 4] {
        if self.big { v.to_be_bytes() } else { v.to_le_bytes() }
    }

    /// Append the directory at `ifd` of `data` to `out`, its long values and child directories
    /// after it.
    fn copy_directory(self, data: &[u8], ifd: usize, out: &mut Vec<u8>, depth: u8) -> Option<()> {
        let count = usize::from(self.u16(data, ifd)?);
        let entries: Vec<&[u8]> = (0..count)
            .filter_map(|i| data.get(ifd + 2 + 12 * i..ifd + 14 + 12 * i))
            .filter(|e| {
                let tag = self.u16(e, 0);
                ![MAKER_NOTE, SUB_IFDS, STRIP_OFFSETS, STRIP_LENGTHS, THUMB_OFFSET, THUMB_LENGTH]
                    .iter()
                    .any(|&dropped| tag == Some(dropped))
                    && self.value_size(e).is_some()
            })
            .collect();
        let start = out.len();
        out.extend_from_slice(&self.put16(u16::try_from(entries.len()).ok()?));
        for entry in &entries {
            out.extend_from_slice(entry);
        }
        // no next directory
        out.extend_from_slice(&[0; 4]);
        for (i, entry) in entries.iter().enumerate() {
            let value = start + 2 + 12 * i + 8;
            let tag = self.u16(entry, 0)?;
            if [EXIF_IFD, GPS_IFD, INTEROP_IFD].contains(&tag) {
                // a pointer: copy what it points to, or leave it pointing nowhere
                let child = self.u32(entry, 8)?;
                let here = u32::try_from(out.len()).ok()?;
                let kept = out.len();
                if depth < 3 && self.copy_directory(data, child, out, depth + 1).is_some() {
                    out[value..value + 4].copy_from_slice(&self.put32(here));
                } else {
                    out.truncate(kept);
                    out[value..value + 4].fill(0);
                }
                continue;
            }
            let size = self.value_size(entry)?;
            if size > 4 {
                let at = self.u32(entry, 8)?;
                let bytes = data.get(at..at.checked_add(size)?)?;
                let here = u32::try_from(out.len()).ok()?;
                out[value..value + 4].copy_from_slice(&self.put32(here));
                out.extend_from_slice(bytes);
                // values start at even offsets
                out.resize(out.len() + size % 2, 0);
            }
            // a file of many entries pointing at one long value must not grow without end
            if out.len() > data.len().saturating_mul(2) {
                return None;
            }
        }
        Some(())
    }

    /// Bytes the value of a 12-byte entry takes; `None` for a type we do not know.
    fn value_size(self, entry: &[u8]) -> Option<usize> {
        let unit = match self.u16(entry, 2)? {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return None,
        };
        self.u32(entry, 4)?.checked_mul(unit)
    }

    fn u32(self, data: &[u8], at: usize) -> Option<usize> {
        let b = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        usize::try_from(if self.big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }).ok()
    }

    /// Where the entry `tag` of the directory at `ifd` starts.
    fn entry(self, data: &[u8], ifd: usize, tag: u16) -> Option<usize> {
        let count = usize::from(self.u16(data, ifd)?);
        (0..count).map(|i| ifd + 2 + 12 * i).find(|at| self.u16(data, *at) == Some(tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacting_drops_the_maker_note_and_keeps_the_rest() {
        let entry = |tag: u16, kind: u16, count: u32, value: u32| {
            [&tag.to_le_bytes()[..], &kind.to_le_bytes(), &count.to_le_bytes(), &value.to_le_bytes()].concat()
        };
        // IFD0 at 8: Make (long string) and the EXIF pointer; EXIF IFD at 38: a maker note and ISO
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend([2, 0]);
        tiff.extend(entry(0x010F, 2, 6, 68));
        tiff.extend(entry(EXIF_IFD, 4, 1, 38));
        tiff.extend([0; 4]);
        tiff.extend([2, 0]);
        tiff.extend(entry(MAKER_NOTE, 7, 1000, 74));
        tiff.extend(entry(0x8827, 3, 1, 400));
        tiff.extend([0; 4]);
        tiff.extend(b"Canon\0");
        tiff.resize(74 + 1000, 0xAB);

        let small = compact(&tiff).unwrap();
        assert!(small.len() < 100, "{}", small.len());
        let t = Tiff::of(&small).unwrap();
        let make = t.entry(&small, 8, 0x010F).unwrap();
        let at = t.u32(&small, make + 8).unwrap();
        assert_eq!(&small[at..at + 6], b"Canon\0");
        let sub = t.u32(&small, t.entry(&small, 8, EXIF_IFD).unwrap() + 8).unwrap();
        assert!(t.entry(&small, sub, MAKER_NOTE).is_none());
        assert_eq!(t.u32(&small, t.entry(&small, sub, 0x8827).unwrap() + 8), Some(400));
        assert!(compact(b"not tiff").is_none());
    }

    #[test]
    fn color_space_becomes_srgb_in_either_byte_order() {
        let mut little = b"II*\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0".to_vec();
        little.extend(b"\x01\0\x01\xa0\x03\0\x01\0\0\0\xff\xff\0\0");
        mark_srgb(&mut little);
        assert_eq!(little[36..38], [1, 0]);

        let mut big = b"MM\0*\0\0\0\x08\0\x01\x87\x69\0\x04\0\0\0\x01\0\0\0\x1a\0\0\0\0".to_vec();
        big.extend(b"\0\x01\xa0\x01\0\x03\0\0\0\x01\xff\xff\0\0");
        mark_srgb(&mut big);
        assert_eq!(big[36..38], [0, 1]);
    }

    #[test]
    fn a_damaged_block_is_left_alone() {
        for junk in [&b""[..], b"II*\0", b"II*\0\xff\xff\xff\xff", b"MM\0*\0\0\0\x08\xff\xff"] {
            let mut data = junk.to_vec();
            drop_thumbnail(&mut data);
            mark_srgb(&mut data);
            assert_eq!(data, junk);
        }
    }
}
