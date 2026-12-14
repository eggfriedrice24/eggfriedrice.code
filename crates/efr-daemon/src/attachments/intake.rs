//! The intake: the checks of a finished upload and of an image of a tool, before a blob
//! is written. One path for every origin.
//!
//! A file that fails a check gets no blob: it goes to a model as its label with the
//! path, and [`Checked::reason`] says why, with the limit that it passed. A PNG or JPEG
//! is decoded once, for the check and the downscale; a GIF or WebP is walked, because
//! efrd has no decoder for them. A PDF goes as content only within the limits of ADR
//! 0026 ([`PDF_MAX_BYTES`], [`PDF_MAX_PAGES`]).

use efr_media::{MediaError, decode, pdf_facts, probe, scale, strip};
use efr_protocol::{AttachmentKind, AttachmentReason, SentForm};
use efr_provider::{PDF_MAX_BYTES, PDF_MAX_PAGES};
use efr_stdx::media::{MediaType, sniff};

/// The most bytes of an image that a model gets: 7.5 MB, which is 10 MB of base64, the
/// limit of one image of the providers. A larger PNG or JPEG is made smaller, and a
/// larger GIF or WebP goes as a path.
pub(crate) const IMAGE_MAX_BYTES: usize = 7_500_000;

/// The head of a file that [`check`] needs when [`needs_whole`] is false: the text
/// check reads this much, as `read_file` does.
pub(crate) const HEAD_BYTES: usize = 8 * 1024;

/// What the intake found in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Checked {
    /// The type from the first bytes: `text/plain` for a text file,
    /// `application/octet-stream` for each other file that is no image or PDF.
    pub(crate) media_type: &'static str,
    /// What kind of file it is. An image that fails its check is `other`: its header
    /// is not to be trusted.
    pub(crate) kind: AttachmentKind,
    /// What a model gets as content and where its bytes are; `None` when the file goes
    /// as a path.
    pub(crate) sent: Option<(SentForm, Sent)>,
    /// Why a file of a kind that a model can read goes as a path: the `reason` of its
    /// event.
    pub(crate) reason: Option<AttachmentReason>,
    /// The limit that the file passed, for `reason`: the bytes of a PDF over
    /// [`PDF_MAX_BYTES`], the pages of a PDF over [`PDF_MAX_PAGES`]. The
    /// `reason_limit` of its event.
    pub(crate) reason_limit: Option<u64>,
}

/// The bytes that a model gets of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sent {
    /// The file as it is: a PDF.
    Original,
    /// The image made ready for a model: smaller, upright or with no metadata.
    Prepared(Vec<u8>),
}

impl Sent {
    /// The bytes that a model gets of the file `original`.
    pub(crate) fn bytes<'a>(&'a self, original: &'a [u8]) -> &'a [u8] {
        match self {
            Sent::Original => original,
            Sent::Prepared(bytes) => bytes,
        }
    }
}

/// True when [`check`] needs the whole file of the head `head`: an image or a PDF. For
/// each other file it needs the first [`HEAD_BYTES`] only.
pub(crate) fn needs_whole(head: &[u8]) -> bool {
    sniff(head).is_some()
}

/// The checks of the file `bytes`, with the image of a model made from it: its longer
/// edge at most `max_edge` pixels, and no metadata. It blocks; one decode at a time is
/// the caller's rule.
pub(crate) fn check(bytes: &[u8], max_edge: u32) -> Checked {
    match sniff(bytes) {
        Some(media @ (MediaType::Png | MediaType::Jpeg)) => decoded(bytes, media, max_edge),
        Some(media @ (MediaType::Gif | MediaType::Webp)) => walked(bytes, media, max_edge),
        Some(MediaType::Pdf) => pdf(bytes),
        _ if is_text(bytes) => plain("text/plain", AttachmentKind::Text),
        _ => plain("application/octet-stream", AttachmentKind::Other),
    }
}

/// A PNG or JPEG: one decode, which checks the size from the header first, then the
/// downscale, or the strip when the image fits as it is. An image that needs more than
/// one decode may hold has too many pixels; one that efrd cannot make small enough is
/// too large.
fn decoded(bytes: &[u8], media: MediaType, max_edge: u32) -> Checked {
    let pixels = AttachmentReason::TooManyPixels;
    let image = match decode(bytes) {
        Ok(image) => image,
        Err(MediaError::TooManyPixels { width, height }) => {
            return unsent(media, width, height, pixels);
        }
        Err(MediaError::TooManyBytes { .. }) => {
            return probe(bytes).map_or_else(
                |_| broken(media),
                |header| unsent(media, header.width, header.height, pixels),
            );
        }
        Err(_) => return broken(media),
    };
    let (width, height) = (image.width(), image.height());
    let kind = AttachmentKind::Image { width, height };
    // NOTE: a turned image needs its pixels turned, because the strip drops the EXIF
    // block that turns it.
    let fits = image.edge() <= max_edge && bytes.len() <= IMAGE_MAX_BYTES && !image.turned();
    let prepared = if fits {
        strip(bytes).map(|stripped| (media, stripped, width, height))
    } else {
        scale(image, max_edge)
            .map(|prepared| (prepared.media, prepared.bytes, prepared.width, prepared.height))
    };
    match prepared {
        Ok((_, sent, ..)) if sent.len() > IMAGE_MAX_BYTES => {
            unsent(media, width, height, AttachmentReason::ImageTooLarge)
        }
        Ok((sent_media, sent, width, height)) => Checked {
            media_type: media.as_str(),
            kind,
            sent: Some((image_form(sent_media, &sent, width, height), Sent::Prepared(sent))),
            reason: None,
            reason_limit: None,
        },
        Err(_) => broken(media),
    }
}

/// A GIF or WebP: the walk of its container is the check and the strip. One that is too
/// large cannot be made smaller.
fn walked(bytes: &[u8], media: MediaType, max_edge: u32) -> Checked {
    let Ok(header) = probe(bytes) else { return broken(media) };
    let (width, height) = (header.width, header.height);
    let stripped = match strip(bytes) {
        Ok(stripped) => stripped,
        Err(MediaError::Animated) => {
            return unsent(media, width, height, AttachmentReason::Animated);
        }
        Err(_) => return broken(media),
    };
    if header.edge() > max_edge || stripped.len() > IMAGE_MAX_BYTES {
        return unsent(media, width, height, AttachmentReason::ImageTooLarge);
    }
    let form = image_form(media, &stripped, width, height);
    Checked {
        media_type: media.as_str(),
        kind: AttachmentKind::Image { width, height },
        sent: Some((form, Sent::Prepared(stripped))),
        reason: None,
        reason_limit: None,
    }
}

/// A PDF: as content only with at most [`PDF_MAX_BYTES`], no password, and a known
/// count of at most [`PDF_MAX_PAGES`] pages. A PDF over a limit names the limit.
fn pdf(bytes: &[u8]) -> Checked {
    let facts = pdf_facts(bytes);
    let (reason, reason_limit) = if bytes.len() as u64 > PDF_MAX_BYTES {
        (Some(AttachmentReason::PdfTooLarge), Some(PDF_MAX_BYTES))
    } else if facts.encrypted {
        (Some(AttachmentReason::PdfLocked), None)
    } else {
        match facts.pages {
            None => (Some(AttachmentReason::PdfPagesUnknown), None),
            Some(pages) if pages > PDF_MAX_PAGES => {
                (Some(AttachmentReason::PdfTooManyPages), Some(u64::from(PDF_MAX_PAGES)))
            }
            Some(_) => (None, None),
        }
    };
    let media_type = MediaType::Pdf.as_str();
    let sent = reason.is_none().then(|| {
        let form = SentForm {
            media_type: media_type.to_owned(),
            bytes: bytes.len() as u64,
            width: None,
            height: None,
        };
        (form, Sent::Original)
    });
    let kind = AttachmentKind::Pdf { pages: facts.pages };
    Checked { media_type, kind, sent, reason, reason_limit }
}

/// True for valid UTF-8 with no NUL in the first [`HEAD_BYTES`]: a text file.
fn is_text(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(HEAD_BYTES)];
    let valid = match std::str::from_utf8(head) {
        Ok(_) => true,
        // NOTE: the cut can fall inside a character, which is no error.
        Err(error) => error.error_len().is_none(),
    };
    valid && !head.contains(&0)
}

/// A file that goes as a path with no reason.
fn plain(media_type: &'static str, kind: AttachmentKind) -> Checked {
    Checked { media_type, kind, sent: None, reason: None, reason_limit: None }
}

/// An image that failed its check.
fn broken(media: MediaType) -> Checked {
    Checked {
        media_type: media.as_str(),
        kind: AttachmentKind::Other,
        sent: None,
        reason: Some(AttachmentReason::BrokenImage),
        reason_limit: None,
    }
}

/// A valid image of `width` x `height` pixels that no model gets as content, for
/// `reason`.
fn unsent(media: MediaType, width: u32, height: u32, reason: AttachmentReason) -> Checked {
    Checked {
        media_type: media.as_str(),
        kind: AttachmentKind::Image { width, height },
        sent: None,
        reason: Some(reason),
        reason_limit: None,
    }
}

/// What a model gets of an image of `media` with `bytes`.
fn image_form(media: MediaType, bytes: &[u8], width: u32, height: u32) -> SentForm {
    SentForm {
        media_type: media.as_str().to_owned(),
        bytes: bytes.len() as u64,
        width: Some(width),
        height: Some(height),
    }
}

#[cfg(test)]
mod tests;
