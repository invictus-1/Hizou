// From Gazou (src-tauri/src/metadata.rs), the suite's picture viewer, where it's tested the same way.
//! Photo information (EXIF) when saving an edited JPEG.
//!
//! The editor encodes pixels in the webview, which writes no metadata at all. So that a saved
//! photo keeps its camera, date taken and so on, the original's EXIF is copied into the new file,
//! adjusted for what changed: the pixels are already upright (Orientation 1), the size may differ
//! and the embedded thumbnail would show the old picture, so it is dropped. On request the
//! location (GPS) is removed, or nothing is copied at all.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Keep {
    All,
    NoLocation,
    Nothing,
}

struct Tiff<'a> {
    d: &'a mut [u8],
    le: bool,
}

impl Tiff<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        let b = self.d.get(at..at + 2)?;
        Some(if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    }
    fn u32(&self, at: usize) -> Option<u32> {
        let b = self.d.get(at..at + 4)?;
        Some(if self.le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    }
    fn set_u16(&mut self, at: usize, v: u16) -> Option<()> {
        let b = if self.le { v.to_le_bytes() } else { v.to_be_bytes() };
        self.d.get_mut(at..at + 2)?.copy_from_slice(&b);
        Some(())
    }
    fn set_u32(&mut self, at: usize, v: u32) -> Option<()> {
        let b = if self.le { v.to_le_bytes() } else { v.to_be_bytes() };
        self.d.get_mut(at..at + 4)?.copy_from_slice(&b);
        Some(())
    }
    /// Entries of the IFD at `ifd`: (entry offset, tag).
    fn entries(&self, ifd: usize) -> Option<Vec<(usize, u16)>> {
        let n = self.u16(ifd)? as usize;
        if n > 1000 || ifd + 2 + n * 12 + 4 > self.d.len() {
            return None;
        }
        (0..n).map(|i| { let e = ifd + 2 + i * 12; Some((e, self.u16(e)?)) }).collect()
    }
    fn type_size(t: u16) -> usize {
        match t {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        }
    }
    /// Sets a SHORT or LONG value held in the entry itself.
    fn set_number(&mut self, e: usize, v: u32) -> Option<()> {
        match self.u16(e + 2)? {
            3 => self.set_u16(e + 8, v.min(u16::MAX as u32) as u16),
            4 => self.set_u32(e + 8, v),
            _ => None,
        }
    }
    /// Zeroes `len` bytes at `at`, or as many as there are.
    fn wipe(&mut self, at: usize, len: usize) {
        let end = at.saturating_add(len).min(self.d.len());
        if let Some(v) = self.d.get_mut(at..end) {
            v.fill(0);
        }
    }
    /// Zeroes the small copies of the picture kept in the photo information: the thumbnail, and
    /// previews some cameras put among their own notes. They show it as it was before editing.
    fn wipe_pictures(&mut self, ifd1: usize) -> Option<()> {
        if ifd1 != 0 && ifd1 < self.d.len() {
            let entries = self.entries(ifd1)?;
            let number = |t: &Self, tags: [u16; 2]| entries.iter().find(|(_, tag)| tags.contains(tag)).map(|(e, _)| (t.u16(e + 2), t.u32(e + 4), *e));
            let value = |t: &Self, f: Option<(Option<u16>, Option<u32>, usize)>| match f? {
                (Some(3), Some(1), e) => t.u16(e + 8).map(usize::from),
                (Some(4), Some(1), e) => t.u32(e + 8).map(|v| v as usize),
                _ => None,
            };
            // JPEG thumbnails (0x0201, 0x0202) or plain pixels (0x0111, 0x0117).
            for (at, len) in [(0x0201, 0x0202), (0x0111, 0x0117)] {
                let (from, size) = (number(self, [at, at]), number(self, [len, len]));
                if from.is_some() {
                    let (from, size) = (value(self, from)?, value(self, size)?);
                    self.wipe(from, size);
                }
            }
            self.wipe_ifd(ifd1)?;
        }
        while let Some((_, _, range)) = largest_jpeg(self.d) {
            self.wipe(range.start, range.len());
        }
        Some(())
    }
    /// Zeroes an IFD's entries and the values they point to, and leaves it empty.
    fn wipe_ifd(&mut self, ifd: usize) -> Option<()> {
        for (e, _) in self.entries(ifd)? {
            let size = Self::type_size(self.u16(e + 2)?) * self.u32(e + 4)? as usize;
            if size > 4 {
                let off = self.u32(e + 8)? as usize;
                if let Some(v) = self.d.get_mut(off..off.saturating_add(size)) {
                    v.fill(0);
                }
            }
            self.d.get_mut(e..e + 12)?.fill(0);
        }
        self.set_u16(ifd, 0)
    }
}

/// Adjusts a TIFF-structured EXIF block (as found after "Exif\0\0") in place for the new image.
fn adjust(tiff: &mut [u8], keep: Keep, width: u32, height: u32) -> Option<()> {
    let le = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let mut t = Tiff { d: tiff, le };
    if t.u16(2)? != 42 {
        return None;
    }
    let ifd0 = t.u32(4)? as usize;
    let entries = t.entries(ifd0)?;
    let mut exif_ifd = None;
    let mut gps = None;
    for &(e, tag) in &entries {
        match tag {
            0x0112 => { t.set_u16(e + 8, 1)?; }
            0x8769 => exif_ifd = t.u32(e + 8).map(|v| v as usize),
            0x8825 => gps = Some(e),
            _ => {}
        }
    }
    let next = ifd0 + 2 + entries.len() * 12;
    let ifd1 = t.u32(next)? as usize;
    t.wipe_pictures(ifd1)?;
    t.set_u32(next, 0)?;
    if let Some(ifd) = exif_ifd {
        for (e, tag) in t.entries(ifd).unwrap_or_default() {
            match tag {
                0xA002 => { t.set_number(e, width); }
                0xA003 => { t.set_number(e, height); }
                // The editor writes sRGB, whatever the camera used.
                0xA001 => { t.set_number(e, 1); }
                _ => {}
            }
        }
    }
    if keep == Keep::NoLocation {
        // Other notes that can say where a photo was taken: XMP, IPTC and Photoshop's.
        for &(e, tag) in &entries {
            if matches!(tag, 0x02BC | 0x83BB | 0x8649) {
                let size = Tiff::type_size(t.u16(e + 2)?) * t.u32(e + 4)? as usize;
                let at = if size > 4 { t.u32(e + 8)? as usize } else { e + 8 };
                t.wipe(at, size);
            }
        }
        if entries.iter().filter(|(_, tag)| *tag == 0x8825).count() > 1 {
            return None;
        }
        if let Some(e) = gps {
            // If it can't be found and wiped, no photo information is kept at all.
            let ifd = t.u32(e + 8)? as usize;
            t.wipe_ifd(ifd)?;
            // Drop the pointer entry: move the later entries up and shorten the list.
            let n = entries.len();
            let end = ifd0 + 2 + n * 12;
            t.d.copy_within(e + 12..end + 4, e);
            t.set_u16(ifd0, (n - 1) as u16)?;
            t.d.get_mut(end - 8..end + 4)?.fill(0);
            t.set_u32(end - 12, 0)?;
        }
    }
    Some(())
}

/// The EXIF block of a JPEG file (the TIFF data after "Exif\0\0"), if it has one.
pub fn jpeg_exif(file: &[u8]) -> Option<&[u8]> {
    if file.get(0..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut pos = 2;
    while pos + 4 <= file.len() && file[pos] == 0xFF {
        let m = file[pos + 1];
        if m == 0xDA || m == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([file[pos + 2], file[pos + 3]]) as usize;
        if len < 2 || pos + 2 + len > file.len() {
            return None;
        }
        if m == 0xE1 && file.get(pos + 4..pos + 10) == Some(b"Exif\0\0") {
            return file.get(pos + 10..pos + 2 + len);
        }
        pos += 2 + len;
    }
    None
}

/// `encoded` (a JPEG from the editor) with the photo information from `exif` (a TIFF block),
/// adjusted as described above. Returns `encoded` unchanged when there's nothing to carry.
pub fn carry(exif: Option<&[u8]>, encoded: Vec<u8>, keep: Keep, width: u32, height: u32) -> Vec<u8> {
    let Some(src) = exif else { return encoded };
    if keep == Keep::Nothing || src.len() + 8 > 65533 {
        return encoded;
    }
    let mut tiff = src.to_vec();
    if adjust(&mut tiff, keep, width, height).is_none() {
        return encoded;
    }
    let Some(at) = app1_insert_point(&encoded) else { return encoded };
    let mut out = Vec::with_capacity(encoded.len() + tiff.len() + 10);
    out.extend_from_slice(&encoded[..at]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&encoded[at..]);
    out
}

/// Where a new APP1 segment goes: after SOI and any JFIF APP0.
pub fn app1_insert_point(file: &[u8]) -> Option<usize> {
    if file.len() < 4 || file[0] != 0xFF || file[1] != 0xD8 {
        return None;
    }
    if file[2] == 0xFF && file[3] == 0xE0 && file.len() >= 6 {
        let len = u16::from_be_bytes([file[4], file[5]]) as usize;
        if 4 + len <= file.len() {
            return Some(4 + len);
        }
    }
    Some(2)
}

/* Pictures hidden in the photo information, such as a camera maker's preview of the photo as it was. From Gazou's rawpreview.rs. */

/// Width, height and byte range of the JPEG starting at `start` (at an SOI marker), if it parses.
/// `pos` is how far it looked.
fn jpeg_at(b: &[u8], start: usize, pos: &mut usize) -> Option<(u32, u32, Range<usize>)> {
    let be16 = |at: usize| -> Option<usize> { Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]) as usize) };
    *pos = start + 2;
    let mut size = None;
    loop {
        // Markers may be padded with extra 0xFF bytes.
        while b.get(*pos) == Some(&0xFF) && b.get(*pos + 1) == Some(&0xFF) {
            *pos += 1;
        }
        if *b.get(*pos)? != 0xFF {
            return None;
        }
        let m = *b.get(*pos + 1)?;
        match m {
            0xD9 => return size.map(|(w, h)| (w, h, start..*pos + 2)),
            0xD0..=0xD7 | 0x01 => {
                *pos += 2;
                continue;
            }
            _ => {}
        }
        let len = be16(*pos + 2)?;
        if len < 2 {
            return None;
        }
        // SOF0..SOF15, except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let h = be16(*pos + 5)? as u32;
            let w = be16(*pos + 7)? as u32;
            if w == 0 || h == 0 {
                return None;
            }
            size = Some((w, h));
        }
        *pos += 2 + len;
        if m == 0xDA {
            // Entropy-coded data runs to the next marker that isn't a stuffed byte or a restart.
            loop {
                let Some(at) = b.get(*pos..)?.iter().position(|&x| x == 0xFF) else {
                    *pos = b.len();
                    return None;
                };
                let at = *pos + at;
                *pos = at;
                let next = *b.get(at + 1)?;
                if next == 0 || (0xD0..=0xD7).contains(&next) {
                    *pos = at + 2;
                } else if next == 0xFF {
                    *pos = at + 1;
                } else {
                    break;
                }
            }
        }
    }
}

/// Every embedded JPEG: its size and byte range. A preview's own EXIF thumbnail sits inside it and
/// isn't counted.
fn jpegs(b: &[u8]) -> Vec<(u32, u32, Range<usize>)> {
    let mut all = Vec::new();
    let mut at = 0;
    // A crafted file can have thousands of starts that each lead through the whole file.
    let mut wasted = 0;
    while at + 3 <= b.len() && wasted <= b.len().saturating_mul(8) {
        let Some(i) = b[at..].iter().position(|&x| x == 0xFF) else { break };
        let i = at + i;
        if b.get(i + 1) == Some(&0xD8) && b.get(i + 2) == Some(&0xFF) {
            let mut end = i;
            if let Some(found) = jpeg_at(b, i, &mut end) {
                at = found.2.end;
                all.push(found);
                continue;
            }
            wasted += end - i;
        }
        at = i + 1;
    }
    all
}

fn area(j: &(u32, u32, Range<usize>)) -> u64 {
    j.0 as u64 * j.1 as u64
}

/// The byte range of the largest embedded JPEG, and its size.
pub fn largest_jpeg(b: &[u8]) -> Option<(u32, u32, Range<usize>)> {
    jpegs(b).into_iter().rev().max_by_key(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IFD0: Orientation 6, ExifIFD pointer, GPS pointer; next IFD = 1 (a thumbnail).
    /// ExifIFD: PixelXDimension, PixelYDimension. GPS IFD: one RATIONAL (out of line).
    fn sample() -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        let push16 = |t: &mut Vec<u8>, v: u16| t.extend_from_slice(&v.to_le_bytes());
        let push32 = |t: &mut Vec<u8>, v: u32| t.extend_from_slice(&v.to_le_bytes());
        // IFD0 at 8: 3 entries → ends at 8 + 2 + 36 + 4 = 50
        push16(&mut t, 3);
        push16(&mut t, 0x0112); push16(&mut t, 3); push32(&mut t, 1); push16(&mut t, 6); push16(&mut t, 0);
        push16(&mut t, 0x8769); push16(&mut t, 4); push32(&mut t, 1); push32(&mut t, 50);
        push16(&mut t, 0x8825); push16(&mut t, 4); push32(&mut t, 1); push32(&mut t, 80);
        push32(&mut t, 200);
        // ExifIFD at 50: 2 entries → ends at 50 + 2 + 24 + 4 = 80
        push16(&mut t, 2);
        push16(&mut t, 0xA002); push16(&mut t, 4); push32(&mut t, 1); push32(&mut t, 4000);
        push16(&mut t, 0xA003); push16(&mut t, 3); push32(&mut t, 1); push16(&mut t, 3000); push16(&mut t, 0);
        push32(&mut t, 0);
        // GPS IFD at 80: 1 entry → ends at 98; its value (8 bytes) at 98
        push16(&mut t, 1);
        push16(&mut t, 2); push16(&mut t, 5); push32(&mut t, 1); push32(&mut t, 98);
        push32(&mut t, 0);
        t.extend_from_slice(&[7; 8]);
        t
    }

    fn jpeg() -> Vec<u8> {
        vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xDA, 0, 2, 0xFF, 0xD9]
    }

    #[test]
    fn carries_and_adjusts() {
        let out = carry(Some(&sample()), jpeg(), Keep::All, 1200, 900);
        let exif = jpeg_exif(&out).unwrap().to_vec();
        assert_eq!(&out[..8], &[0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2]);
        let mut e = exif.clone();
        let t = Tiff { d: &mut e, le: true };
        assert_eq!(t.u16(8 + 2 + 8), Some(1)); // orientation
        assert_eq!(t.u32(46), Some(0)); // no next IFD
        assert_eq!(t.u32(50 + 2 + 8), Some(1200));
        assert_eq!(t.u16(50 + 2 + 12 + 8), Some(900));
        assert_eq!(t.u16(8), Some(3)); // GPS kept
        assert_eq!(&exif[98..106], &[7; 8]);
    }

    #[test]
    fn removes_location() {
        let out = carry(Some(&sample()), jpeg(), Keep::NoLocation, 10, 10);
        let mut e = jpeg_exif(&out).unwrap().to_vec();
        assert!(e[98..106].iter().all(|&b| b == 0), "GPS values wiped");
        let t = Tiff { d: &mut e, le: true };
        assert_eq!(t.u16(8), Some(2));
        assert_eq!(t.u16(8 + 2), Some(0x0112));
        assert_eq!(t.u16(8 + 2 + 12), Some(0x8769));
        assert_eq!(t.u32(8 + 2 + 24), Some(0)); // next IFD
        assert_eq!(t.u16(80), Some(0)); // GPS IFD emptied
        assert!(!e.windows(2).any(|w| w == [0x25, 0x88]), "no GPS pointer left");
    }

    #[test]
    fn nothing_and_damaged() {
        assert_eq!(carry(Some(&sample()), jpeg(), Keep::Nothing, 1, 1), jpeg());
        assert_eq!(carry(Some(b"II*\0\xff\xff\0\0"), jpeg(), Keep::All, 1, 1), jpeg());
        assert_eq!(carry(None, jpeg(), Keep::All, 1, 1), jpeg());
    }
}
