//! Checks a picture file piece by piece and rebuilds it from only the parts that draw the picture.
//! Everything else is left out: camera data and location (EXIF, XMP), comments, color profiles,
//! embedded previews, and anything tacked on after the end. Every length is checked before it is used.

/// A picture rebuilt without its extras.
#[derive(Debug, PartialEq)]
pub struct Clean {
    pub ext: &'static str,
    pub bytes: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// More than one frame (GIF or WebP).
    pub moving: bool,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn clean(b: &[u8]) -> Result<Clean, String> {
    let out = if b.starts_with(&[0xFF, 0xD8]) {
        jpeg(b)
    } else if b.starts_with(PNG) {
        png(b)
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        gif(b)
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        webp(b)
    } else {
        return Err("That isn't a picture Hangar can keep.".into());
    };
    out.filter(|c| c.w > 0 && c.h > 0).ok_or_else(|| "That picture file is damaged.".into())
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32)
}

fn le24(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 3).map(|x| u32::from_le_bytes([x[0], x[1], x[2], 0]))
}

fn jpeg(b: &[u8]) -> Option<Clean> {
    let mut out = vec![0xFF, 0xD8];
    let (mut w, mut h, mut scanned) = (0, 0, false);
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        let m = *b.get(i + 1)?;
        if m == 0xFF {
            i += 1; // fill byte
            continue;
        }
        if m == 0xD9 {
            out.extend([0xFF, 0xD9]);
            return scanned.then_some(Clean { ext: "jpg", bytes: out, w, h, moving: false });
        }
        let len = be16(b, i + 2)?;
        let seg = b.get(i..i + 2 + len).filter(|_| len >= 2)?;
        i += seg.len();
        match m {
            // Frame header: the size.
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                h = be16(seg, 5)? as u32;
                w = be16(seg, 7)? as u32;
                out.extend(seg);
            }
            // Tables, and Adobe's note on how the colors are stored.
            0xC4 | 0xCC | 0xDB | 0xDD => out.extend(seg),
            0xEE if seg.len() == 16 && seg[4..].starts_with(b"Adobe") => out.extend(seg),
            // A scan: its header, then data up to the next marker.
            0xDA => {
                scanned = true;
                out.extend(seg);
                let from = i;
                while !(*b.get(i)? == 0xFF && !matches!(*b.get(i + 1)?, 0x00 | 0xFF | 0xD0..=0xD7)) {
                    i += 1;
                }
                out.extend(&b[from..i]);
            }
            _ => {}
        }
    }
}

fn png(b: &[u8]) -> Option<Clean> {
    let mut out = PNG.to_vec();
    let (mut w, mut h, mut data) = (0, 0, false);
    let mut i = PNG.len();
    loop {
        let len = u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize;
        let chunk = b.get(i..i.checked_add(len)?.checked_add(12)?)?;
        let kind = &chunk[4..8];
        if (i == PNG.len()) != (kind == b"IHDR") {
            return None;
        }
        i += chunk.len();
        match kind {
            b"IHDR" if len == 13 => {
                w = u32::from_be_bytes(chunk[8..12].try_into().ok()?);
                h = u32::from_be_bytes(chunk[12..16].try_into().ok()?);
            }
            b"IDAT" => data = true,
            b"IEND" if data => {
                out.extend(chunk);
                return Some(Clean { ext: "png", bytes: out, w, h, moving: false });
            }
            b"PLTE" | b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" => {}
            b"IHDR" | b"IEND" => return None,
            _ => continue,
        }
        out.extend(chunk);
    }
}

/// The end of a run of GIF data blocks that starts at `i`.
fn gif_blocks(b: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let n = *b.get(i)? as usize;
        i += 1 + n;
        if n == 0 {
            return Some(i);
        }
    }
}

fn gif(b: &[u8]) -> Option<Clean> {
    let table = |flags: u8| if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
    let (w, h) = (le16(b, 6)?, le16(b, 8)?);
    let mut i = 13 + table(*b.get(10)?);
    let mut out = b.get(..i)?.to_vec();
    let mut frames = 0;
    loop {
        let from = i;
        match *b.get(i)? {
            0x21 => {
                let label = *b.get(i + 1)?;
                i = gif_blocks(b, i + 2)?;
                let block = b.get(from..i)?;
                // Frame timing, and how often to repeat. Comments, text and other programs' blocks go.
                let repeats = label == 0xFF && block.len() == 19 && (block[3..].starts_with(b"NETSCAPE2.0") || block[3..].starts_with(b"ANIMEXTS1.0"));
                if (label == 0xF9 && block.len() == 8) || repeats {
                    out.extend(block);
                }
            }
            0x2C => {
                i = gif_blocks(b, i + 11 + table(*b.get(i + 9)?))?;
                out.extend(b.get(from..i)?);
                frames += 1;
            }
            0x3B => {
                out.push(0x3B);
                return (frames > 0).then_some(Clean { ext: "gif", bytes: out, w, h, moving: frames > 1 });
            }
            _ => return None,
        }
    }
}

/// The chunk at `i` (name, contents) and where the next one starts.
fn riff_chunk(b: &[u8], i: usize) -> Option<(&[u8], &[u8], usize)> {
    let len = u32::from_le_bytes(b.get(i + 4..i + 8)?.try_into().ok()?) as usize;
    let end = (i + 8).checked_add(len)?;
    Some((&b[i..i + 4], b.get(i + 8..end)?, end + len % 2))
}

fn put_riff(out: &mut Vec<u8>, kind: &[u8], body: &[u8]) {
    out.extend(kind);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

fn webp(b: &[u8]) -> Option<Clean> {
    let end = (u32::from_le_bytes(b[4..8].try_into().ok()?) as usize).checked_add(8)?;
    let b = b.get(..end)?;
    let mut body = b"WEBP".to_vec();
    let (mut size, mut frames, mut still) = (None, 0, false);
    let mut i = 12;
    while i < b.len() {
        let (kind, data, next) = riff_chunk(b, i)?;
        i = next;
        match kind {
            b"VP8X" => {
                size = Some((le24(data, 4)? + 1, le24(data, 7)? + 1));
                let mut head = data[..10].to_vec();
                head[0] &= 0x12; // see-through and moving; no color profile, EXIF or XMP
                put_riff(&mut body, kind, &head);
            }
            b"ANIM" if data.len() == 6 => put_riff(&mut body, kind, data),
            b"ALPH" => put_riff(&mut body, kind, data),
            b"VP8 " => {
                still = true;
                size = size.or(Some((le16(data, 6)? & 0x3FFF, le16(data, 8)? & 0x3FFF)));
                put_riff(&mut body, kind, data);
            }
            b"VP8L" => {
                still = true;
                let bits = u32::from_le_bytes(data.get(1..5)?.try_into().ok()?);
                size = size.or(Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1)));
                put_riff(&mut body, kind, data);
            }
            b"ANMF" => {
                let mut frame = data.get(..16)?.to_vec();
                let mut j = 16;
                while j < data.len() {
                    let (k, d, n) = riff_chunk(data, j)?;
                    j = n;
                    if matches!(k, b"ALPH" | b"VP8 " | b"VP8L") {
                        put_riff(&mut frame, k, d);
                    }
                }
                frames += 1;
                put_riff(&mut body, kind, &frame);
            }
            _ => {}
        }
    }
    let (w, h) = size.filter(|_| still || frames > 0)?;
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend(b"RIFF");
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    Some(Clean { ext: "webp", bytes: out, w, h, moving: frames > 1 })
}

/// Small made-up picture files for tests. Each holds "SECRET" everywhere a file can carry extras.
#[cfg(test)]
pub mod samples {
    use super::{put_riff, PNG};

    pub fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let seg = |m: u8, body: &[u8]| [&[0xFF, m][..], &(body.len() as u16 + 2).to_be_bytes(), body].concat();
        let size = [&[8][..], &h.to_be_bytes(), &w.to_be_bytes(), &[1, 1, 0x11, 0]].concat();
        [
            &[0xFF, 0xD8][..],
            &seg(0xE0, b"JFIF\0SECRET"),
            &seg(0xE1, b"Exif\0\0SECRET"),
            &seg(0xFE, b"SECRET"),
            &seg(0xDB, &[0; 65]),
            &seg(0xC0, &size),
            &seg(0xDA, &[1, 1, 0, 0, 63, 0]),
            &[1, 2, 0xFF, 0x00, 3, 0xFF, 0xD0, 4, 0xFF, 0xD9],
            b"SECRET",
        ]
        .concat()
    }

    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let chunk = |kind: &[u8], body: &[u8]| [&(body.len() as u32).to_be_bytes()[..], kind, body, &[0; 4]].concat();
        let size = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        [PNG, &chunk(b"IHDR", &size), &chunk(b"tEXt", b"SECRET"), &chunk(b"eXIf", b"SECRET"), &chunk(b"IDAT", &[1, 2, 3]), &chunk(b"IEND", b""), b"SECRET"].concat()
    }

    pub fn gif(w: u16, h: u16, frames: usize) -> Vec<u8> {
        let mut b = [&b"GIF89a"[..], &w.to_le_bytes(), &h.to_le_bytes(), &[0x80, 0, 0], &[0; 6]].concat();
        b.extend(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
        b.extend(b"\x21\xFF\x0BXMP DataXMP\x06SECRET\x00");
        b.extend(b"\x21\xFE\x06SECRET\x00");
        for _ in 0..frames {
            b.extend([0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
            b.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
        }
        b.push(0x3B);
        b.extend(b"SECRET");
        b
    }

    pub fn webp(w: u32, h: u32, frames: usize) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        let mut head = vec![0x2E, 0, 0, 0];
        head.extend(&(w - 1).to_le_bytes()[..3]);
        head.extend(&(h - 1).to_le_bytes()[..3]);
        put_riff(&mut body, b"VP8X", &head);
        put_riff(&mut body, b"ICCP", b"SECRET");
        put_riff(&mut body, b"ANIM", &[0; 6]);
        for _ in 0..frames {
            let mut f = vec![0; 16];
            put_riff(&mut f, b"VP8L", &[0x2F, 0, 0, 0, 0]);
            put_riff(&mut f, b"NOTE", b"SECRET");
            put_riff(&mut body, b"ANMF", &f);
        }
        put_riff(&mut body, b"EXIF", b"SECRET");
        put_riff(&mut body, b"XMP ", b"SECRET!");
        [b"RIFF", &(body.len() as u32).to_le_bytes()[..], &body, b"SECRET"].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<(&'static str, Vec<u8>, bool)> {
        vec![
            ("jpg", samples::jpeg(40, 30), false),
            ("png", samples::png(40, 30), false),
            ("gif", samples::gif(40, 30, 3), true),
            ("gif", samples::gif(40, 30, 1), false),
            ("webp", samples::webp(40, 30, 2), true),
        ]
    }

    #[test]
    fn extras_are_left_out_and_the_picture_stays() {
        for (ext, file, moving) in all() {
            let c = clean(&file).unwrap();
            assert_eq!((c.ext, c.w, c.h, c.moving), (ext, 40, 30, moving));
            assert!(!c.bytes.windows(6).any(|w| w == b"SECRET"), "{ext} kept something");
            assert_eq!(clean(&c.bytes).unwrap(), c, "{ext}: cleaning twice changes nothing");
        }
        assert!(clean(&samples::gif(4, 4, 2)).unwrap().bytes.windows(11).any(|w| w == b"NETSCAPE2.0"), "it still repeats");
        assert_eq!(clean(&samples::webp(4, 4, 2)).unwrap().bytes[20], 0x02, "no flags for parts that are gone");
    }

    /// Cut short anywhere, or with any byte changed: an error or a picture, never a crash.
    #[test]
    fn damaged_files_are_refused_without_a_crash() {
        for (ext, file, _) in all() {
            let whole = clean(&file).unwrap().bytes;
            for n in 0..whole.len() {
                assert!(clean(&whole[..n]).is_err(), "{ext} cut at {n}");
            }
            for at in 0..file.len() {
                for v in [0, 1, 0x7F, 0x80, 0xFF] {
                    let mut bad = file.clone();
                    bad[at] = v;
                    let _ = clean(&bad);
                }
            }
        }
        for not in [&b""[..], b"<svg onload=x>", b"BM123456789012", b"MZ"] {
            assert!(clean(not).is_err());
        }
    }
}
