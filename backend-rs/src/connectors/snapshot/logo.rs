//! A logo a source sends: the bytes of a PNG in base64, never a URL, so no browser ever loads
//! an image from a host a source chose.
//!
//! The bytes are untrusted and end up served from Picsou's own origin. They are read in this
//! order, and the first step that fails refuses the image:
//!
//! 1. the text is short enough to decode under [`MAX_BYTES`], and is base64;
//! 2. the bytes start with the PNG signature: no other format is read, so an SVG, which is a
//!    document that can carry script, never gets further than this;
//! 3. the header's dimensions fit [`MIN_SIDE`] to [`MAX_SIDE`], read from its first bytes before
//!    anything is inflated: a small file that announces a huge image is refused on them alone;
//! 4. the image decodes, with its allocations capped;
//! 5. it is encoded again as a plain RGBA PNG, which is what is stored and served. Nothing of
//!    the file the source sent is kept: no text chunk, no colour profile, no second frame.
//!
//! The logo of a position is stored where the marks of shares and funds are (`instrument_logo`)
//! and served by the same route. Only a line no market quotes is written: its code is its
//! account's own, while the mark of a listed instrument is one row for every member who holds
//! it, which a source never writes.

use std::collections::HashMap;
use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use serde::Serialize;

use super::model::SnapshotHolding;
use crate::connectors::sidecar::JobResult;
use crate::db::DbHandle;
use crate::ledger::providers::UNLISTED_LINE_PREFIX;
use crate::market::instrument_logos::MAX_IMAGE_BYTES;

/// The file a source may send, once decoded from base64.
pub const MAX_BYTES: usize = 48 * 1024;
/// A logo is a small square mark: below, it blurs on a dense screen; above, it is a picture.
pub const MIN_SIDE: u32 = 32;
pub const MAX_SIDE: u32 = 256;
/// How many images one snapshot may carry, a dark one counted apart: each is decoded. A line
/// sent without a logo keeps its own, so a source with more sends them over several snapshots.
pub const MAX_LOGOS: usize = 100;
/// The type every stored logo is served with.
pub const CONTENT_TYPE: &str = "image/png";
/// What decoding may allocate: sixteen times the largest image read, 256 x 256 in RGBA.
const MAX_DECODE_BYTES: u64 = 4 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The longest base64 text that decodes under [`MAX_BYTES`].
const fn max_text() -> usize {
    MAX_BYTES.div_ceil(3) * 4
}

/// The PNG to store for the logo a source sent, or why it is refused.
pub fn read(encoded: &str) -> Result<Vec<u8>, String> {
    let too_large = || format!("must be at most {} KB once decoded", MAX_BYTES / 1024);
    if encoded.len() > max_text() {
        return Err(too_large());
    }
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| "must be the base64 of a PNG image".to_owned())?;
    if bytes.len() > MAX_BYTES {
        return Err(too_large());
    }
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err("must be a PNG image: no other format is read".to_owned());
    }
    let unreadable = || "is not a PNG that can be read".to_owned();
    let (width, height) = dimensions(&bytes).ok_or_else(unreadable)?;
    let fits = |side: u32| (MIN_SIDE..=MAX_SIDE).contains(&side);
    if !fits(width) || !fits(height) {
        return Err(format!("must be {MIN_SIDE} to {MAX_SIDE} pixels a side"));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    let mut bounded = ImageReader::with_format(Cursor::new(bytes.as_slice()), ImageFormat::Png);
    bounded.limits(limits);
    let decoded = bounded.decode().map_err(|_| unreadable())?;
    let mut stored = Vec::new();
    DynamicImage::ImageRgba8(decoded.to_rgba8())
        .write_to(&mut Cursor::new(&mut stored), ImageFormat::Png)
        .map_err(|_| unreadable())?;
    // An image of noise can grow when written again without its palette.
    if stored.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "is too detailed: over {} KB once written again without its palette",
            MAX_IMAGE_BYTES / 1024
        ));
    }
    Ok(stored)
}

/// The width and height a PNG announces, read where the format puts them: its first chunk, IHDR.
/// A decoder would first inflate what comes before the pixels, such as a colour profile.
fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let side = |at: usize| {
        let four: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(four))
    };
    Some((side(16)?, side(20)?))
}

/// The logo of one position, checked and written again: what a write stores as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub light: Vec<u8>,
    pub dark: Option<Vec<u8>>,
}

/// A stored logo: its light image and its dark one.
type StoredLogo = (Option<Vec<u8>>, Option<Vec<u8>>);

/// What became of the logos an account's lines came with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogosWritten {
    pub stored: usize,
    /// The same image as the one stored: its address, and a browser's copy of it, stay.
    pub unchanged: usize,
    /// A listed line: its mark is Picsou's own reference data, shared by every member.
    pub skipped_listed: usize,
}

/// Writes the logos the lines of one account came with, in the caller's transaction. None when
/// no line has one. A line without a logo keeps the one stored for it, and the same logo sent
/// without its dark image keeps that one; another logo takes the dark image it comes with, if any.
pub(super) async fn write(
    conn: &mut DbHandle<'_>,
    account_key: &str,
    holdings: &[SnapshotHolding],
    logos: &HashMap<String, Logo>,
    now: DateTime<Utc>,
) -> JobResult<Option<LogosWritten>> {
    let mut written = LogosWritten::default();
    for holding in holdings {
        // Read with the document's checks, by the position's id: nothing is decoded here.
        let Some(Logo { light, dark }) = logos.get(&holding.id) else {
            continue;
        };
        let ticker = holding.stored_ticker(account_key);
        if !ticker.starts_with(UNLISTED_LINE_PREFIX) {
            written.skipped_listed += 1;
            continue;
        }
        let known: Option<StoredLogo> =
            crate::db::query_as("SELECT image, image_dark FROM instrument_logo WHERE ticker = $1")
                .bind(&ticker)
                .fetch_optional(&mut *conn)
                .await?;
        if let Some((image, image_dark)) = known
            && image.as_ref() == Some(light)
            && (dark.is_none() || image_dark == *dark)
        {
            written.unchanged += 1;
            continue;
        }
        crate::db::query(
            "INSERT INTO instrument_logo (ticker, status, image, content_type, image_dark, \
             content_type_dark, attempted_at, fetched_at) VALUES ($1, 'STORED', $2, $3, $4, $5, $6, $6) \
             ON CONFLICT (ticker) DO UPDATE SET status = EXCLUDED.status, image = EXCLUDED.image, \
             content_type = EXCLUDED.content_type, image_dark = EXCLUDED.image_dark, \
             content_type_dark = EXCLUDED.content_type_dark, \
             attempted_at = EXCLUDED.attempted_at, fetched_at = EXCLUDED.fetched_at",
        )
        .bind(&ticker)
        .bind(light.as_slice())
        .bind(CONTENT_TYPE)
        .bind(dark.as_deref())
        .bind(dark.as_ref().map(|_| CONTENT_TYPE))
        .bind(now)
        .execute(&mut *conn)
        .await?;
        written.stored += 1;
    }
    Ok((written != LogosWritten::default()).then_some(written))
}

#[cfg(test)]
mod tests {
    use image::{GrayImage, Luma, Rgba, RgbaImage};

    use super::*;

    fn png(image: &DynamicImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn square(side: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(side, side, Rgba([10, 120, 200, 255]));
        png(&DynamicImage::ImageRgba8(image))
    }

    fn sent(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }

    #[test]
    fn a_png_is_stored_written_again_and_nothing_else_of_the_file_is_kept() {
        let mut file = square(64);
        // What a file may carry after its image: a second document, a script.
        file.extend_from_slice(b"<svg onload=\"alert(1)\"/>");
        let stored = read(&sent(&file)).expect("a logo");
        assert!(stored.starts_with(&PNG_SIGNATURE));
        assert!(!stored.windows(4).any(|window| window == b"<svg"));
        let back = image::load_from_memory_with_format(&stored, ImageFormat::Png).unwrap();
        assert_eq!((back.width(), back.height()), (64, 64));
        assert_eq!(back.to_rgba8().get_pixel(0, 0), &Rgba([10, 120, 200, 255]));
        // Written again, it is the same bytes: a logo sent twice is known as unchanged.
        assert_eq!(read(&sent(&stored)).as_deref(), Ok(stored.as_slice()));
        for side in [MIN_SIDE, MAX_SIDE] {
            assert!(read(&sent(&square(side))).is_ok(), "{side}");
        }
    }

    #[test]
    fn another_type_is_refused_whatever_it_says_it_is() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>"#;
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F'];
        let webp = b"RIFF\x24\x00\x00\x00WEBPVP8 ";
        let gif = b"GIF89a\x40\x00\x40\x00";
        for other in [&svg[..], &jpeg[..], &webp[..], &gif[..], &b""[..]] {
            let refusal = read(&sent(other)).unwrap_err();
            assert!(refusal.contains("PNG image"), "{refusal}");
        }
        // Not base64 at all, a data URL, and a URL.
        for text in [
            "not base64!",
            "data:image/png;base64,AAAA",
            "https://example.org/logo.png",
        ] {
            let refusal = read(text).unwrap_err();
            assert!(refusal.contains("base64"), "{refusal}");
        }
    }

    #[test]
    fn a_truncated_file_is_refused() {
        // Pixels that do not compress to a few bytes, so half the file is half the image.
        let varied = RgbaImage::from_fn(64, 64, |x, y| {
            Rgba([(x * 7 + y * 13) as u8, (x * y) as u8, (x ^ y) as u8, 255])
        });
        let whole = png(&DynamicImage::ImageRgba8(varied));
        assert!(read(&sent(&whole)).is_ok());
        // Cut inside the pixels, inside the header, and right after the signature.
        for kept in [whole.len() / 2, 20, PNG_SIGNATURE.len()] {
            let refusal = read(&sent(&whole[..kept])).unwrap_err();
            assert!(refusal.contains("can be read"), "{kept}: {refusal}");
        }
        // The signature, then anything.
        let mut noise = PNG_SIGNATURE.to_vec();
        noise.extend_from_slice(&[0x55; 200]);
        assert!(read(&sent(&noise)).unwrap_err().contains("can be read"));
    }

    #[test]
    fn an_image_too_large_or_too_small_is_refused() {
        for (width, height) in [
            (MAX_SIDE + 1, 64),
            (64, MAX_SIDE + 1),
            (MIN_SIDE - 1, 64),
            (64, 1),
        ] {
            let image = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
            let refusal = read(&sent(&png(&DynamicImage::ImageRgba8(image)))).unwrap_err();
            assert!(
                refusal.contains("pixels a side"),
                "{width}x{height}: {refusal}"
            );
        }
        // A file over the cap is refused on its length, before it is even decoded from base64.
        let mut heavy = square(64);
        heavy.resize(MAX_BYTES + 1, 0);
        assert!(read(&sent(&heavy)).unwrap_err().contains("at most 48 KB"));
        assert!(
            read(&"A".repeat(max_text() + 4))
                .unwrap_err()
                .contains("at most 48 KB")
        );
    }

    #[test]
    fn a_huge_image_is_refused_on_its_first_bytes() {
        // Signature and IHDR alone: whatever would follow, a colour profile that inflates to
        // tens of megabytes for one, is never looked at.
        let image = GrayImage::from_pixel(MAX_SIDE + 1, 64, Luma([255]));
        let huge = png(&DynamicImage::ImageLuma8(image));
        let refusal = read(&sent(&huge[..33])).unwrap_err();
        assert!(refusal.contains("pixels a side"), "{refusal}");
    }

    #[test]
    fn a_decompression_bomb_is_refused_on_its_header() {
        // A few kilobytes that announce four million pixels: one flat colour compresses to
        // almost nothing, and decoding it to RGBA would take 16 MB.
        let bomb = png(&DynamicImage::ImageLuma8(GrayImage::from_pixel(
            2000,
            2000,
            Luma([255]),
        )));
        assert!(bomb.len() < MAX_BYTES, "{} bytes", bomb.len());
        let refusal = read(&sent(&bomb)).unwrap_err();
        assert!(refusal.contains("pixels a side"), "{refusal}");
    }
}
