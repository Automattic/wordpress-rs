//! Telling an image's format, and whether it's animated, from its bytes.

/// The file format of an image, read from its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ImageFileFormat {
    Jpeg,
    Png,
    Gif,
    Webp,
    Heic,
    Avif,
    Bmp,
    Ico,
}

/// What an image's bytes say about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ImageFileInfo {
    pub format: ImageFileFormat,
    /// Whether the image has more than one frame: a GIF, PNG or WebP animation, or an AVIF or
    /// HEIC image sequence.
    pub is_animated: bool,
}

/// Returns the format of the image in `bytes`, or `None` when they aren't an image in a format
/// the apps can show, such as an HTML page or an SVG.
///
/// Only the start of the file is read, except for a GIF, whose frames are counted by skipping
/// through its blocks without decoding them.
#[uniffi::export]
pub fn image_file_info(bytes: Vec<u8>) -> Option<ImageFileInfo> {
    read_image_file_info(&bytes)
}

/// The same as [`image_file_info`], without taking ownership of the bytes.
pub fn read_image_file_info(bytes: &[u8]) -> Option<ImageFileInfo> {
    let info = |format, is_animated| {
        Some(ImageFileInfo {
            format,
            is_animated,
        })
    };
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        info(ImageFileFormat::Jpeg, false)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        info(ImageFileFormat::Png, is_animated_png(bytes))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        info(ImageFileFormat::Gif, gif_frame_count(bytes) > 1)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        info(ImageFileFormat::Webp, is_animated_webp(bytes))
    } else if is_bmp(bytes) {
        info(ImageFileFormat::Bmp, false)
    } else if is_ico(bytes) {
        info(ImageFileFormat::Ico, false)
    } else {
        iso_media_info(bytes)
    }
}

/// A BMP starts with `BM`, which a text file can too, so the size of the header that follows
/// must also be one a BMP uses.
fn is_bmp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"BM")
        && bytes.get(14..18).is_some_and(|size| {
            let size = u32::from_le_bytes([size[0], size[1], size[2], size[3]]);
            [12, 40, 52, 56, 64, 108, 124].contains(&size)
        })
}

/// An ICO file starts with a zero, a type of 1 and at least one image. Each image's entry has a
/// zero reserved byte.
fn is_ico(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0, 0, 1, 0])
        && bytes.get(4..6).is_some_and(|count| count != [0, 0])
        && bytes.get(9) == Some(&0)
}

/// An APNG has an `acTL` chunk with more than one frame before its first `IDAT` chunk.
fn is_animated_png(bytes: &[u8]) -> bool {
    let mut offset = 8;
    while let Some(header) = bytes.get(offset..offset + 8) {
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        match &header[4..8] {
            b"acTL" => {
                return bytes.get(offset + 8..offset + 12).is_some_and(|frames| {
                    u32::from_be_bytes([frames[0], frames[1], frames[2], frames[3]]) > 1
                });
            }
            b"IDAT" => return false,
            _ => {}
        }
        // The chunk's length, type, data and CRC.
        offset = offset.saturating_add(12).saturating_add(length);
    }
    false
}

/// Counts a GIF's frames, stopping at two. A truncated file counts the frames before the cut.
fn gif_frame_count(bytes: &[u8]) -> usize {
    // The header and the logical screen descriptor, then the global color table if there is one.
    let Some(&packed) = bytes.get(10) else {
        return 0;
    };
    let mut offset = 13 + color_table_size(packed);
    let mut frames = 0;
    while frames < 2 {
        match bytes.get(offset) {
            // An extension: its label, then its sub-blocks.
            Some(0x21) => match skip_sub_blocks(bytes, offset + 2) {
                Some(next) => offset = next,
                None => break,
            },
            // An image: its descriptor, its local color table, the LZW code size, then its data.
            Some(0x2C) => {
                let Some(&packed) = bytes.get(offset + 9) else {
                    break;
                };
                frames += 1;
                match skip_sub_blocks(bytes, offset + 10 + color_table_size(packed) + 1) {
                    Some(next) => offset = next,
                    None => break,
                }
            }
            // The trailer, or bytes that aren't a block.
            _ => break,
        }
    }
    frames
}

/// The size of the color table a GIF descriptor's packed byte announces, or 0 if it has none.
fn color_table_size(packed: u8) -> usize {
    if packed & 0x80 == 0 {
        0
    } else {
        3 << ((packed & 0x07) + 1)
    }
}

/// Returns the offset after the sub-blocks starting at `offset`, which end with an empty one.
fn skip_sub_blocks(bytes: &[u8], mut offset: usize) -> Option<usize> {
    loop {
        let size = *bytes.get(offset)? as usize;
        offset += 1 + size;
        if size == 0 {
            return Some(offset);
        }
    }
}

/// An animated WebP is an extended (`VP8X`) file with the animation flag set.
fn is_animated_webp(bytes: &[u8]) -> bool {
    bytes.get(12..16) == Some(b"VP8X") && bytes.get(20).is_some_and(|flags| flags & 0x02 != 0)
}

/// AVIF and HEIC files are ISO media files whose `ftyp` box lists brands for the format. The
/// sequence brands mark an animation.
fn iso_media_info(bytes: &[u8]) -> Option<ImageFileInfo> {
    if bytes.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let ftyp = bytes.get(8..size.min(bytes.len()))?;
    // The major brand, the minor version, then the compatible brands.
    let brands: Vec<&[u8; 4]> = ftyp
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(_, brand)| brand)
        .collect();
    let has = |wanted: &[&[u8; 4]]| brands.iter().any(|brand| wanted.contains(brand));
    let info = |format, is_animated| {
        Some(ImageFileInfo {
            format,
            is_animated,
        })
    };
    if has(&[b"avis"]) {
        info(ImageFileFormat::Avif, true)
    } else if has(&[b"avif"]) {
        info(ImageFileFormat::Avif, false)
    } else if has(&[b"hevc", b"hevx", b"msf1"]) {
        info(ImageFileFormat::Heic, true)
    } else if has(&[b"heic", b"heix", b"heim", b"heis", b"mif1"]) {
        info(ImageFileFormat::Heic, false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn info(format: ImageFileFormat, is_animated: bool) -> Option<ImageFileInfo> {
        Some(ImageFileInfo {
            format,
            is_animated,
        })
    }

    fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in chunks {
            bytes.extend((data.len() as u32).to_be_bytes());
            bytes.extend(*kind);
            bytes.extend(*data);
            bytes.extend([0; 4]);
        }
        bytes
    }

    /// A GIF with a global color table, an extension and `frames` one-pixel images.
    fn gif(frames: usize) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend([1, 0, 1, 0, 0x80, 0, 0]);
        bytes.extend([0; 6]);
        bytes.extend([0x21, 0xF9, 4, 0, 0, 0, 0, 0]);
        for _ in 0..frames {
            bytes.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
            bytes.extend([2, 2, 0x4C, 0x01, 0]);
        }
        bytes.push(0x3B);
        bytes
    }

    fn webp(chunk: &[u8; 4], flags: u8) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
        bytes.extend(chunk);
        bytes.extend([10, 0, 0, 0, flags, 0, 0, 0]);
        bytes
    }

    /// A BMP file header, then a DIB header of `header_size` bytes.
    fn bmp(header_size: u32) -> Vec<u8> {
        let mut bytes = b"BM".to_vec();
        bytes.extend([0; 12]);
        bytes.extend(header_size.to_le_bytes());
        bytes.extend(vec![0; header_size as usize - 4]);
        bytes
    }

    fn ftyp(brands: &[&[u8; 4]]) -> Vec<u8> {
        let size = 16 + 4 * (brands.len() - 1);
        let mut bytes = (size as u32).to_be_bytes().to_vec();
        bytes.extend(b"ftyp");
        bytes.extend(brands[0]);
        bytes.extend([0; 4]);
        for brand in &brands[1..] {
            bytes.extend(*brand);
        }
        bytes.extend(b"\0\0\0\x08meta");
        bytes
    }

    #[rstest]
    #[case::jpeg(vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10], info(ImageFileFormat::Jpeg, false))]
    #[case::png(png(&[(b"IHDR", &[0; 13]), (b"IDAT", &[0; 4])]), info(ImageFileFormat::Png, false))]
    #[case::apng(png(&[(b"IHDR", &[0; 13]), (b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]), (b"IDAT", &[0; 4])]), info(ImageFileFormat::Png, true))]
    #[case::apng_with_one_frame(png(&[(b"IHDR", &[0; 13]), (b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]), (b"IDAT", &[0; 4])]), info(ImageFileFormat::Png, false))]
    #[case::gif_with_one_frame(gif(1), info(ImageFileFormat::Gif, false))]
    #[case::animated_gif(gif(3), info(ImageFileFormat::Gif, true))]
    #[case::truncated_gif(gif(1)[..20].to_vec(), info(ImageFileFormat::Gif, false))]
    #[case::webp(webp(b"VP8 ", 0), info(ImageFileFormat::Webp, false))]
    #[case::extended_webp(webp(b"VP8X", 0x10), info(ImageFileFormat::Webp, false))]
    #[case::animated_webp(webp(b"VP8X", 0x12), info(ImageFileFormat::Webp, true))]
    #[case::avif(ftyp(&[b"avif", b"mif1", b"miaf"]), info(ImageFileFormat::Avif, false))]
    #[case::avif_sequence(ftyp(&[b"avis", b"avif", b"msf1"]), info(ImageFileFormat::Avif, true))]
    #[case::heic(ftyp(&[b"heic", b"mif1"]), info(ImageFileFormat::Heic, false))]
    #[case::heic_sequence(ftyp(&[b"msf1", b"hevc"]), info(ImageFileFormat::Heic, true))]
    #[case::bmp(bmp(40), info(ImageFileFormat::Bmp, false))]
    #[case::os2_bmp(bmp(12), info(ImageFileFormat::Bmp, false))]
    #[case::text_starting_with_bm(b"BMW owners club newsletter".to_vec(), None)]
    #[case::ico(vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0], info(ImageFileFormat::Ico, false))]
    #[case::ico_with_no_images(vec![0, 0, 1, 0, 0, 0, 16, 16, 0, 0], None)]
    #[case::mp4(ftyp(&[b"isom", b"mp41"]), None)]
    #[case::html(b"<!DOCTYPE html><html>".to_vec(), None)]
    #[case::svg(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(), None)]
    #[case::empty(vec![], None)]
    fn reads_the_format_from_the_bytes(
        #[case] bytes: Vec<u8>,
        #[case] expected: Option<ImageFileInfo>,
    ) {
        assert_eq!(image_file_info(bytes), expected);
    }
}
