//! Telling an image's format, and whether it's animated, from its bytes.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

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
    info_from(&mut SliceSource(bytes))
}

/// The same as [`image_file_info`], for the image in the file at `path`. Reads the file in
/// chunks, so a large image is never held in memory.
pub fn read_image_file_info_at(path: &Path) -> io::Result<Option<ImageFileInfo>> {
    let mut source = FileSource::open(path)?;
    let info = info_from(&mut source);
    match source.error.take() {
        Some(error) => Err(error),
        None => Ok(info),
    }
}

/// Bytes the format is read from. `get` returns `None` past the end.
trait ByteSource {
    fn get(&mut self, range: Range<usize>) -> Option<&[u8]>;

    fn byte(&mut self, offset: usize) -> Option<u8> {
        self.get(offset..offset + 1).map(|bytes| bytes[0])
    }

    fn u32_be(&mut self, offset: usize) -> Option<u32> {
        self.get(offset..offset + 4)
            .map(|bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u32_le(&mut self, offset: usize) -> Option<u32> {
        self.get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn starts_with(&mut self, prefix: &[u8]) -> bool {
        self.get(0..prefix.len()) == Some(prefix)
    }
}

struct SliceSource<'a>(&'a [u8]);

impl ByteSource for SliceSource<'_> {
    fn get(&mut self, range: Range<usize>) -> Option<&[u8]> {
        self.0.get(range)
    }
}

/// Reads a file through a window of [`FileSource::WINDOW`] bytes, moved as reads need.
struct FileSource {
    file: File,
    window: Vec<u8>,
    window_start: usize,
    /// The first read error. The format reads it as the end of the file.
    error: Option<io::Error>,
}

impl FileSource {
    const WINDOW: usize = 64 * 1024;

    fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: File::open(path)?,
            window: Vec::new(),
            window_start: 0,
            error: None,
        })
    }

    /// Fills the window from `start`, with at least `len` bytes unless the file ends first.
    fn fill(&mut self, start: usize, len: usize) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(start as u64))?;
        self.window.clear();
        (&mut self.file)
            .take(len.max(Self::WINDOW) as u64)
            .read_to_end(&mut self.window)?;
        self.window_start = start;
        Ok(())
    }
}

impl ByteSource for FileSource {
    fn get(&mut self, range: Range<usize>) -> Option<&[u8]> {
        let in_window =
            range.start >= self.window_start && range.end <= self.window_start + self.window.len();
        if !in_window
            && self.error.is_none()
            && let Err(error) = self.fill(range.start, range.len())
        {
            self.error = Some(error);
        }
        if self.error.is_some() {
            return None;
        }
        let start = range.start.checked_sub(self.window_start)?;
        self.window.get(start..start + range.len())
    }
}

fn info_from(source: &mut impl ByteSource) -> Option<ImageFileInfo> {
    let info = |format, is_animated| {
        Some(ImageFileInfo {
            format,
            is_animated,
        })
    };
    if source.starts_with(&[0xFF, 0xD8, 0xFF]) {
        info(ImageFileFormat::Jpeg, false)
    } else if source.starts_with(b"\x89PNG\r\n\x1a\n") {
        info(ImageFileFormat::Png, is_animated_png(source))
    } else if source.starts_with(b"GIF87a") || source.starts_with(b"GIF89a") {
        info(ImageFileFormat::Gif, gif_frame_count(source) > 1)
    } else if source.starts_with(b"RIFF") && source.get(8..12) == Some(b"WEBP") {
        info(ImageFileFormat::Webp, is_animated_webp(source))
    } else if is_bmp(source) {
        info(ImageFileFormat::Bmp, false)
    } else if is_ico(source) {
        info(ImageFileFormat::Ico, false)
    } else {
        iso_media_info(source)
    }
}

/// A BMP starts with `BM`, which a text file can too, so the size of the header that follows
/// must also be one a BMP uses.
fn is_bmp(source: &mut impl ByteSource) -> bool {
    source.starts_with(b"BM")
        && source
            .u32_le(14)
            .is_some_and(|size| [12, 40, 52, 56, 64, 108, 124].contains(&size))
}

/// An ICO file starts with a zero, a type of 1 and at least one image. Each image's entry has a
/// zero reserved byte.
fn is_ico(source: &mut impl ByteSource) -> bool {
    source.starts_with(&[0, 0, 1, 0])
        && source.get(4..6).is_some_and(|count| count != [0, 0])
        && source.byte(9) == Some(0)
}

/// An APNG has an `acTL` chunk with more than one frame before its first `IDAT` chunk.
fn is_animated_png(source: &mut impl ByteSource) -> bool {
    let mut offset = 8;
    while let Some(length) = source.u32_be(offset) {
        match source.get(offset + 4..offset + 8) {
            Some(b"acTL") => return source.u32_be(offset + 8).is_some_and(|frames| frames > 1),
            Some(b"IDAT") | None => return false,
            _ => {}
        }
        // The chunk's length, type, data and CRC.
        offset = offset.saturating_add(12).saturating_add(length as usize);
    }
    false
}

/// Counts a GIF's frames, stopping at two. A truncated file counts the frames before the cut.
fn gif_frame_count(source: &mut impl ByteSource) -> usize {
    // The header and the logical screen descriptor, then the global color table if there is one.
    let Some(packed) = source.byte(10) else {
        return 0;
    };
    let mut offset = 13 + color_table_size(packed);
    let mut frames = 0;
    while frames < 2 {
        match source.byte(offset) {
            // An extension: its label, then its sub-blocks.
            Some(0x21) => match skip_sub_blocks(source, offset + 2) {
                Some(next) => offset = next,
                None => break,
            },
            // An image: its descriptor, its local color table, the LZW code size, then its data.
            Some(0x2C) => {
                let Some(packed) = source.byte(offset + 9) else {
                    break;
                };
                frames += 1;
                match skip_sub_blocks(source, offset + 10 + color_table_size(packed) + 1) {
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
fn skip_sub_blocks(source: &mut impl ByteSource, mut offset: usize) -> Option<usize> {
    loop {
        let size = source.byte(offset)? as usize;
        offset += 1 + size;
        if size == 0 {
            return Some(offset);
        }
    }
}

/// An animated WebP is an extended (`VP8X`) file with the animation flag set.
fn is_animated_webp(source: &mut impl ByteSource) -> bool {
    source.get(12..16) == Some(b"VP8X") && source.byte(20).is_some_and(|flags| flags & 0x02 != 0)
}

/// AVIF and HEIC files are ISO media files whose `ftyp` box lists brands for the format. The
/// sequence brands mark an animation.
fn iso_media_info(source: &mut impl ByteSource) -> Option<ImageFileInfo> {
    if source.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let size = source.u32_be(0)? as usize;
    let ftyp = source.get(8..size)?;
    // The major brand, the minor version, then the compatible brands.
    let brands: Vec<[u8; 4]> = ftyp
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(_, brand)| *brand)
        .collect();
    let has = |wanted: &[&[u8; 4]]| brands.iter().any(|brand| wanted.contains(&brand));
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
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &bytes).unwrap();
        assert_eq!(read_image_file_info_at(file.path()).unwrap(), expected);
        assert_eq!(image_file_info(bytes), expected);
    }

    #[test]
    fn a_gif_frame_longer_than_the_read_window_is_skipped_in_a_file() {
        let mut bytes = gif(0);
        bytes.pop();
        for _ in 0..2 {
            bytes.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2]);
            // Sub-blocks adding up to more than the window.
            for _ in 0..(FileSource::WINDOW / 255 + 2) {
                bytes.push(255);
                bytes.extend([0; 255]);
            }
            bytes.push(0);
        }
        bytes.push(0x3B);
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &bytes).unwrap();

        assert_eq!(
            read_image_file_info_at(file.path()).unwrap(),
            info(ImageFileFormat::Gif, true)
        );
    }

    #[test]
    fn a_missing_file_is_an_error() {
        assert!(read_image_file_info_at(Path::new("/nonexistent/image.jpg")).is_err());
    }
}
