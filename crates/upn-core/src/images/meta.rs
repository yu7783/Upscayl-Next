//! What a picture carries besides its pixels: orientation, EXIF, XMP, IPTC,
//! text and the colour profile. Read from and written into the containers
//! without exiftool. Pixels are never rotated: the orientation tag keeps photos
//! upright.

use crate::types::ImageFormat;

const EXIF_HEADER: &[u8] = b"Exif\0\0";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_MORE_HEADER: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const ICC_HEADER: &[u8] = b"ICC_PROFILE\0";
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const PNG_XMP: &[u8] = b"XML:com.adobe.xmp\0";
/// The most one JPEG segment holds.
const SEGMENT: usize = 65533;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Metadata {
    /// The EXIF orientation, 2 to 8; 0 and 1 mean upright.
    pub orientation: u16,
    /// The EXIF block, a TIFF structure.
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
    /// The colour profile. It describes the pixels, so it always stays.
    pub icc: Option<Vec<u8>>,
    /// JPEG segments that only a JPEG can take: IPTC, more XMP, comments.
    jpeg: Vec<(u8, Vec<u8>)>,
    /// PNG text chunks that only a PNG can take.
    png: Vec<([u8; 4], Vec<u8>)>,
}

/// The segments of a JPEG up to the picture data: marker, payload and the bytes
/// of the whole segment.
fn segments(bytes: &[u8]) -> Vec<(u8, &[u8], &[u8])> {
    let mut found = Vec::new();
    let mut at = 2;
    while at + 4 <= bytes.len() && bytes[at] == 0xff {
        let marker = bytes[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        if marker == 0xda || length < 2 || at + 2 + length > bytes.len() {
            break;
        }
        let end = at + 2 + length;
        found.push((marker, &bytes[at + 4..end], &bytes[at..end]));
        at = end;
    }
    found
}

/// The chunks of a PNG: name, data and the bytes of the whole chunk.
fn png_chunks(bytes: &[u8]) -> Vec<([u8; 4], &[u8], &[u8])> {
    let mut found = Vec::new();
    let mut at = PNG_SIGNATURE.len();
    while let Some(head) = bytes.get(at..at + 8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let Some(whole) = bytes.get(at..at.saturating_add(length).saturating_add(12)) else {
            break;
        };
        let name = [head[4], head[5], head[6], head[7]];
        found.push((name, &whole[8..8 + length], whole));
        at += whole.len();
    }
    found
}

/// The chunks of a WebP: name and data.
fn webp_chunks(bytes: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut found = Vec::new();
    let mut at = 12;
    while let Some(head) = bytes.get(at..at + 8) {
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(data) = bytes.get(at + 8..(at + 8).saturating_add(length)) else {
            break;
        };
        found.push(([head[0], head[1], head[2], head[3]], data));
        at += 8 + length + length % 2;
    }
    found
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

/// The orientation tag of the first image directory of an EXIF block.
fn orientation_of(tiff: &[u8]) -> u16 {
    let little = tiff.starts_with(b"II");
    let number = |at: usize, size: usize| -> Option<u32> {
        let part = tiff.get(at..at.checked_add(size)?)?;
        let add = |sum: u32, &byte: &u8| (sum << 8) | u32::from(byte);
        Some(if little {
            part.iter().rev().fold(0, add)
        } else {
            part.iter().fold(0, add)
        })
    };
    let find = || {
        let directory = number(4, 4)? as usize;
        let count = number(directory, 2)? as usize;
        (0..count)
            .map(|i| directory + 2 + i * 12)
            .find(|&entry| number(entry, 2) == Some(0x0112))
            .and_then(|entry| number(entry + 8, 2))
    };
    find().map_or(0, |value| if value <= 8 { value as u16 } else { 0 })
}

/// An EXIF block that says nothing but the orientation.
fn orientation_block(orientation: u16) -> Vec<u8> {
    let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0; 6]);
    tiff
}

impl Metadata {
    /// Everything of a JPEG, PNG or WebP file, except the colour profile, which
    /// the decoder reads. Other files carry nothing.
    pub fn read(bytes: &[u8]) -> Metadata {
        let mut meta = Metadata::default();
        if bytes.starts_with(&[0xff, 0xd8]) {
            for (marker, data, _) in segments(bytes) {
                if marker == 0xe1 && data.starts_with(EXIF_HEADER) {
                    meta.exif
                        .get_or_insert_with(|| data[EXIF_HEADER.len()..].to_vec());
                } else if marker == 0xe1 && data.starts_with(XMP_HEADER) {
                    meta.xmp = Some(data[XMP_HEADER.len()..].to_vec());
                } else if marker == 0xed
                    || marker == 0xfe
                    || (marker == 0xe1 && data.starts_with(XMP_MORE_HEADER))
                {
                    meta.jpeg.push((marker, data.to_vec()));
                }
            }
        } else if bytes.starts_with(PNG_SIGNATURE) {
            for (name, data, _) in png_chunks(bytes) {
                match &name {
                    b"eXIf" => meta.exif = Some(data.to_vec()),
                    b"iTXt" if data.starts_with(PNG_XMP) => {
                        // Compression flag and method, language, translation.
                        let rest = &data[PNG_XMP.len()..];
                        if rest.first() == Some(&0) {
                            meta.xmp = rest[2.min(rest.len())..]
                                .splitn(3, |&b| b == 0)
                                .nth(2)
                                .map(<[u8]>::to_vec);
                        }
                    }
                    b"tEXt" | b"zTXt" | b"iTXt" => meta.png.push((name, data.to_vec())),
                    _ => {}
                }
            }
        } else if is_webp(bytes) {
            for (name, data) in webp_chunks(bytes) {
                match &name {
                    b"EXIF" => {
                        let data = data.strip_prefix(EXIF_HEADER).unwrap_or(data);
                        meta.exif = Some(data.to_vec());
                    }
                    b"XMP " => meta.xmp = Some(data.to_vec()),
                    _ => {}
                }
            }
        }
        meta.orientation = meta.exif.as_deref().map_or(0, orientation_of);
        meta
    }

    /// A colour profile and nothing else, for pictures that are upright.
    pub fn profile(icc: Option<Vec<u8>>) -> Metadata {
        Metadata {
            icc,
            ..Metadata::default()
        }
    }

    /// What goes into a result: everything, or only what is needed to show the
    /// pixels as the source showed them.
    pub fn kept(&self, copy_all: bool) -> Metadata {
        if copy_all {
            return self.clone();
        }
        Metadata {
            orientation: self.orientation,
            icc: self.icc.clone(),
            ..Metadata::default()
        }
    }

    pub fn gray_profile(&self) -> bool {
        self.icc
            .as_deref()
            .is_some_and(|icc| icc.get(16..20) == Some(b"GRAY"))
    }

    fn exif_block(&self) -> Option<Vec<u8>> {
        match &self.exif {
            Some(exif) => Some(exif.clone()),
            None => (self.orientation > 1).then(|| orientation_block(self.orientation)),
        }
    }

    /// The encoded picture `bytes` with this metadata in it. The second value
    /// says what did not fit.
    pub fn embed(&self, bytes: Vec<u8>, format: ImageFormat) -> (Vec<u8>, Option<String>) {
        if self.icc.is_none() && self.orientation <= 1 && self.is_bare() {
            return (bytes, None);
        }
        match format {
            ImageFormat::Jpg => self.jpeg_with(bytes),
            ImageFormat::Png => (self.png_with(bytes), None),
            ImageFormat::Webp => (self.webp_with(bytes), None),
        }
    }

    /// Nothing to write.
    fn is_bare(&self) -> bool {
        self.exif.is_none() && self.xmp.is_none() && self.jpeg.is_empty() && self.png.is_empty()
    }

    fn jpeg_with(&self, bytes: Vec<u8>) -> (Vec<u8>, Option<String>) {
        if !bytes.starts_with(&[0xff, 0xd8]) {
            return (bytes, Some("The result is not a JPEG file.".into()));
        }
        let mut lost = Vec::new();
        let mut added = Vec::new();
        let mut add = |marker: u8, parts: &[&[u8]]| {
            let length: usize = parts.iter().map(|p| p.len()).sum();
            if length > SEGMENT {
                return false;
            }
            added.extend_from_slice(&[0xff, marker]);
            added.extend_from_slice(&(length as u16 + 2).to_be_bytes());
            parts.iter().for_each(|p| added.extend_from_slice(p));
            true
        };
        if let Some(exif) = self.exif_block() {
            if !add(0xe1, &[EXIF_HEADER, &exif]) {
                lost.push("EXIF");
                if self.orientation > 1 {
                    add(0xe1, &[EXIF_HEADER, &orientation_block(self.orientation)]);
                }
            }
        }
        if let Some(xmp) = &self.xmp {
            if !add(0xe1, &[XMP_HEADER, xmp]) {
                lost.push("XMP");
            }
        }
        if let Some(icc) = &self.icc {
            let room = SEGMENT - ICC_HEADER.len() - 2;
            let count = icc.len().div_ceil(room);
            if count <= 255 {
                for (i, part) in icc.chunks(room).enumerate() {
                    add(0xe2, &[ICC_HEADER, &[i as u8 + 1, count as u8], part]);
                }
            }
        }
        for (marker, data) in &self.jpeg {
            add(*marker, &[data]);
        }

        // Behind the JFIF header, without what the encoder had of the same kind.
        let mut head = vec![0xff, 0xd8];
        let mut others = Vec::new();
        let mut end = 2;
        for (marker, data, whole) in segments(&bytes) {
            end += whole.len();
            let replaced = (marker == 0xe1 && data.starts_with(EXIF_HEADER))
                || (marker == 0xe2 && data.starts_with(ICC_HEADER) && self.icc.is_some())
                || (marker == 0xe1 && data.starts_with(XMP_HEADER) && self.xmp.is_some());
            if marker == 0xe0 {
                head.extend_from_slice(whole);
            } else if !replaced {
                others.extend_from_slice(whole);
            }
        }
        head.extend_from_slice(&added);
        head.extend_from_slice(&others);
        head.extend_from_slice(&bytes[end..]);
        let lost = (!lost.is_empty()).then(|| {
            format!(
                "The {} data is too large for a JPEG file.",
                lost.join(" and ")
            )
        });
        (head, lost)
    }

    fn png_with(&self, bytes: Vec<u8>) -> Vec<u8> {
        if !bytes.starts_with(PNG_SIGNATURE) {
            return bytes;
        }
        let mut result = PNG_SIGNATURE.to_vec();
        for (name, data, whole) in png_chunks(&bytes) {
            let replaced = match &name {
                b"eXIf" => true,
                // sRGB and a profile exclude each other.
                b"iCCP" | b"sRGB" => self.icc.is_some(),
                b"iTXt" => self.xmp.is_some() && data.starts_with(PNG_XMP),
                _ => false,
            };
            if !replaced {
                result.extend_from_slice(whole);
            }
            if &name != b"IHDR" {
                continue;
            }
            if let Some(icc) = &self.icc {
                let mut data = b"ICC profile\0\0".to_vec();
                data.extend_from_slice(&zlib_stored(icc));
                png_chunk(&mut result, b"iCCP", &data);
            }
            if let Some(exif) = self.exif_block() {
                png_chunk(&mut result, b"eXIf", &exif);
            }
            if let Some(xmp) = &self.xmp {
                let mut data = PNG_XMP.to_vec();
                data.extend_from_slice(&[0; 4]);
                data.extend_from_slice(xmp);
                png_chunk(&mut result, b"iTXt", &data);
            }
            for (name, data) in &self.png {
                png_chunk(&mut result, name, data);
            }
        }
        result
    }

    fn webp_with(&self, bytes: Vec<u8>) -> Vec<u8> {
        let exif = self.exif_block();
        if !is_webp(&bytes) || (self.icc.is_none() && exif.is_none() && self.xmp.is_none()) {
            return bytes;
        }
        let chunks = webp_chunks(&bytes);
        let mut size = None;
        let mut alpha = false;
        for (name, data) in &chunks {
            let le = |at: usize| u32::from(u16::from_le_bytes([data[at], data[at + 1]]));
            match name {
                b"VP8X" if data.len() >= 10 => {
                    let side =
                        |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], 0]);
                    size = Some((side(4) + 1, side(7) + 1));
                    alpha |= data[0] & 0x10 != 0;
                }
                b"VP8 " if data.len() >= 10 => {
                    size = size.or(Some((le(6) & 0x3fff, le(8) & 0x3fff)));
                }
                b"VP8L" if data.len() >= 5 => {
                    let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
                    size = size.or(Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)));
                    alpha |= bits & (1 << 28) != 0;
                }
                b"ALPH" => alpha = true,
                _ => {}
            }
        }
        let Some((width, height)) = size else {
            return bytes;
        };
        let mut flags = 0u8;
        flags |= if self.icc.is_some() { 0x20 } else { 0 };
        flags |= if alpha { 0x10 } else { 0 };
        flags |= if exif.is_some() { 0x08 } else { 0 };
        flags |= if self.xmp.is_some() { 0x04 } else { 0 };
        let mut header = vec![flags, 0, 0, 0];
        header.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        header.extend_from_slice(&(height - 1).to_le_bytes()[..3]);

        let mut body = b"WEBP".to_vec();
        webp_chunk(&mut body, b"VP8X", &header);
        if let Some(icc) = &self.icc {
            webp_chunk(&mut body, b"ICCP", icc);
        }
        for (name, data) in &chunks {
            if matches!(name, b"ALPH" | b"VP8 " | b"VP8L") {
                webp_chunk(&mut body, name, data);
            }
        }
        if let Some(exif) = &exif {
            webp_chunk(&mut body, b"EXIF", exif);
        }
        if let Some(xmp) = &self.xmp {
            webp_chunk(&mut body, b"XMP ", xmp);
        }
        let mut result = b"RIFF".to_vec();
        result.extend_from_slice(&(body.len() as u32).to_le_bytes());
        result.extend_from_slice(&body);
        result
    }
}

fn webp_chunk(to: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    to.extend_from_slice(name);
    to.extend_from_slice(&(data.len() as u32).to_le_bytes());
    to.extend_from_slice(data);
    if data.len() % 2 == 1 {
        to.push(0);
    }
}

fn png_chunk(to: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    to.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = to.len();
    to.extend_from_slice(name);
    to.extend_from_slice(data);
    let mut crc = !0u32;
    for &byte in &to[start..] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    to.extend_from_slice(&(!crc).to_be_bytes());
}

/// A zlib stream without compression; profiles are small.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut result = vec![0x78, 0x01];
    let mut parts = data.chunks(65535).peekable();
    while let Some(part) = parts.next() {
        result.push(u8::from(parts.peek().is_none()));
        let length = part.len() as u16;
        result.extend_from_slice(&length.to_le_bytes());
        result.extend_from_slice(&(!length).to_le_bytes());
        result.extend_from_slice(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    result.extend_from_slice(&((b << 16) | a).to_be_bytes());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(format: ImageFormat, alpha: bool) -> Vec<u8> {
        let mut pixels = crate::Pixels::new(5, 3, vec![200; 60]).unwrap();
        if !alpha {
            pixels.rgba.chunks_mut(4).for_each(|p| p[3] = 255);
        }
        let save = crate::images::write::Save {
            format,
            compression: 0,
            png_level: None,
            meta: Metadata::default(),
            face: None,
            face_required: false,
        };
        crate::images::write::encode(&pixels, &save).unwrap()
    }

    /// Something shaped like a profile; only the colour space is looked at.
    fn profile() -> Vec<u8> {
        let mut icc = vec![7; 70_001];
        icc[16..20].copy_from_slice(b"RGB ");
        icc
    }

    fn decoded(bytes: &[u8]) -> (u32, u32, Option<Vec<u8>>) {
        use image::ImageDecoder;
        let reader = image::ImageReader::new(std::io::Cursor::new(bytes));
        let mut decoder = reader
            .with_guessed_format()
            .unwrap()
            .into_decoder()
            .unwrap();
        let icc = decoder.icc_profile().unwrap();
        let image = image::DynamicImage::from_decoder(decoder).unwrap();
        (image.width(), image.height(), icc)
    }

    #[test]
    fn every_container_keeps_what_was_put_in() {
        let meta = Metadata {
            orientation: 6,
            exif: Some(orientation_block(6)),
            xmp: Some(b"<x:xmpmeta/>".to_vec()),
            icc: Some(profile()),
            ..Metadata::default()
        };
        for (format, alpha) in [
            (ImageFormat::Png, true),
            (ImageFormat::Jpg, false),
            (ImageFormat::Webp, true),
            (ImageFormat::Webp, false),
        ] {
            let (bytes, lost) = meta.embed(encoded(format, alpha), format);
            assert_eq!(lost, None);
            let read = Metadata::read(&bytes);
            assert_eq!((read.orientation, &read.xmp), (6, &meta.xmp), "{format:?}");
            assert_eq!(read.exif, meta.exif, "{format:?}");
            assert_eq!(decoded(&bytes), (5, 3, Some(profile())), "{format:?}");
            // A second time replaces, not adds.
            let (again, _) = meta.embed(bytes.clone(), format);
            assert_eq!(again, bytes, "{format:?}");
        }
    }

    #[test]
    fn only_orientation_and_profile_stay_without_copying() {
        let meta = Metadata {
            orientation: 3,
            exif: Some(b"II*\0 camera secrets".to_vec()),
            xmp: Some(b"secret".to_vec()),
            jpeg: vec![(0xfe, b"comment".to_vec())],
            ..Metadata::default()
        };
        let (bytes, _) = meta
            .kept(false)
            .embed(encoded(ImageFormat::Jpg, false), ImageFormat::Jpg);
        let read = Metadata::read(&bytes);
        assert_eq!((read.orientation, read.xmp, read.jpeg.len()), (3, None, 0));
        assert_eq!(read.exif, Some(orientation_block(3)));

        // Too much for a JPEG: the orientation still goes in.
        let big = Metadata {
            exif: Some(vec![0; 70_000]),
            ..meta
        };
        let (bytes, lost) = big.embed(encoded(ImageFormat::Jpg, false), ImageFormat::Jpg);
        assert!(lost.unwrap().contains("EXIF"));
        assert_eq!(Metadata::read(&bytes).orientation, 3);
        let plain = encoded(ImageFormat::Png, false);
        assert_eq!(
            Metadata::default().embed(plain.clone(), ImageFormat::Png).0,
            plain
        );
    }
}
