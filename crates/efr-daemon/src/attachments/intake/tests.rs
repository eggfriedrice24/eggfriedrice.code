use efr_protocol::{AttachmentKind, AttachmentReason};
use efr_provider::{PDF_MAX_BYTES, PDF_MAX_PAGES};
use pretty_assertions::assert_eq;

use super::{HEAD_BYTES, Sent, check, needs_whole};
use efr_test_support::attachments::PIXEL_PNG;

/// A lossless WebP of `width` x `height`: one `VP8L` chunk with its header.
fn webp(width: u16, height: u16) -> Vec<u8> {
    let bits = u32::from(width - 1) | (u32::from(height - 1) << 14);
    let mut chunk = b"VP8L\x05\0\0\0\x2f".to_vec();
    chunk.extend_from_slice(&bits.to_le_bytes());
    chunk.push(0);
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(4 + chunk.len()).unwrap().to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&chunk);
    out
}

/// A GIF of `width` x 1 pixel with one comment.
fn gif(width: u16) -> Vec<u8> {
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&width.to_le_bytes());
    gif.extend_from_slice(&[1, 0, 0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff]);
    gif.extend_from_slice(b"\x21\xfe\x07comment\0");
    gif.extend_from_slice(&[0x2c, 0, 0, 0, 0]);
    gif.extend_from_slice(&width.to_le_bytes());
    gif.extend_from_slice(&[1, 0, 0, 2, 2, 0x4c, 0x01, 0, 0x3b]);
    gif
}

/// A PDF of a browser print with `pages` pages, then `trailer` in its trailer.
fn pdf(pages: u32, trailer: &str) -> Vec<u8> {
    format!(
        "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Kids [] /Count {pages} >>\nendobj\n\
         trailer\n<< /Size 3 /Root 1 0 R {trailer}>>\n%%EOF\n"
    )
    .into_bytes()
}

#[test]
fn a_whole_png_goes_as_content_with_its_size() {
    let checked = check(PIXEL_PNG, 2000);
    assert_eq!(checked.media_type, "image/png");
    assert_eq!(checked.kind, AttachmentKind::Image { width: 1, height: 1 });
    let (form, sent) = checked.sent.expect("content");
    assert_eq!(
        (form.media_type.as_str(), form.width, form.height),
        ("image/png", Some(1), Some(1))
    );
    assert!(matches!(sent, Sent::Prepared(_)), "the strip makes a new image");
    assert_eq!(form.bytes, sent.bytes(PIXEL_PNG).len() as u64);
}

#[test]
fn a_cut_png_is_broken_and_its_kind_is_no_image() {
    let checked = check(&PIXEL_PNG[..40], 2000);
    assert_eq!(
        (checked.kind, checked.sent, checked.reason, checked.reason_limit),
        (AttachmentKind::Other, None, Some(AttachmentReason::BrokenImage), None)
    );
}

#[test]
fn an_image_over_50_megapixels_goes_as_a_path_with_its_size() {
    let mut header = PIXEL_PNG.to_vec();
    header[16..20].copy_from_slice(&10_000_u32.to_be_bytes());
    header[20..24].copy_from_slice(&5_001_u32.to_be_bytes());
    let checked = check(&header, 2000);
    assert_eq!(checked.kind, AttachmentKind::Image { width: 10_000, height: 5_001 });
    assert_eq!(
        (checked.sent, checked.reason, checked.reason_limit),
        (None, Some(AttachmentReason::TooManyPixels), None)
    );
}

#[test]
fn a_webp_wider_than_the_edge_is_too_large_and_one_within_it_goes_as_content() {
    let wide = check(&webp(3000, 2), 2000);
    assert_eq!(wide.kind, AttachmentKind::Image { width: 3000, height: 2 });
    assert_eq!(
        (wide.sent, wide.reason, wide.reason_limit),
        (None, Some(AttachmentReason::ImageTooLarge), None)
    );
    let small = check(&webp(40, 30), 2000);
    assert_eq!((small.sent.is_some(), small.reason), (true, None));
}

#[test]
fn a_gif_loses_its_comment_and_one_wider_than_the_edge_goes_as_a_path() {
    let original = gif(40);
    let checked = check(&original, 2000);
    let (form, sent) = checked.sent.expect("content");
    assert_eq!(form.media_type, "image/gif");
    assert!(!sent.bytes(&original).windows(7).any(|w| w == b"comment"));

    let wide = check(&gif(3000), 2000);
    assert_eq!(wide.kind, AttachmentKind::Image { width: 3000, height: 1 });
    assert_eq!((wide.sent, wide.reason), (None, Some(AttachmentReason::ImageTooLarge)));
    let cut = check(&original[..original.len() - 4], 2000);
    assert_eq!(cut.reason, Some(AttachmentReason::BrokenImage));
}

#[test]
fn an_animated_webp_goes_as_a_path_with_its_size() {
    // NOTE: RIFF, a VP8X chunk with the animation flag and a canvas of 40 x 30, and an
    // ANIM chunk.
    let mut webp = b"RIFF\x24\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0\x27\0\0\x1d\0\0".to_vec();
    webp.extend_from_slice(b"ANIM\x06\0\0\0\0\0\0\0\0\0");
    let checked = check(&webp, 2000);
    assert_eq!(checked.kind, AttachmentKind::Image { width: 40, height: 30 });
    assert_eq!((checked.sent, checked.reason), (None, Some(AttachmentReason::Animated)));
}

/// Each PDF that goes as a path names its reason, and a PDF over a limit names the
/// limit that the intake used.
#[test]
fn a_pdf_goes_as_content_as_it_is_within_the_limits_and_as_a_path_with_its_reason() {
    let small = check(&pdf(3, ""), 2000);
    assert_eq!(small.kind, AttachmentKind::Pdf { pages: Some(3) });
    let (form, sent) = small.sent.expect("content");
    assert_eq!((form.media_type.as_str(), sent), ("application/pdf", Sent::Original));
    assert_eq!((small.reason, small.reason_limit), (None, None));

    let mut large = pdf(3, "");
    large.resize(6 * 1024 * 1024, b' ');
    let cases = [
        (large, AttachmentReason::PdfTooLarge, Some(PDF_MAX_BYTES)),
        (pdf(101, ""), AttachmentReason::PdfTooManyPages, Some(u64::from(PDF_MAX_PAGES))),
        (pdf(3, "/Encrypt 4 0 R "), AttachmentReason::PdfLocked, None),
        (b"%PDF-1.4\n<< /Type /Catalog >>\n".to_vec(), AttachmentReason::PdfPagesUnknown, None),
    ];
    for (bytes, reason, limit) in cases {
        let checked = check(&bytes, 2000);
        assert_eq!(
            (checked.sent.is_none(), checked.reason, checked.reason_limit),
            (true, Some(reason), limit),
            "{reason:?}"
        );
    }
}

#[test]
fn only_an_image_or_a_pdf_needs_more_than_the_head() {
    assert!(needs_whole(PIXEL_PNG));
    assert!(needs_whole(&pdf(3, "")));
    assert!(!needs_whole(b"fn main() {}\n"));
    let mut text = "x".repeat(HEAD_BYTES).into_bytes();
    text.push(0);
    assert_eq!(check(&text, 2000).kind, AttachmentKind::Text, "a NUL past the head");
}

#[test]
fn a_text_file_and_any_other_file_go_as_a_path_with_no_reason() {
    let text = check("fn main() {}\n".as_bytes(), 2000);
    assert_eq!(
        (text.media_type, text.kind, text.reason),
        ("text/plain", AttachmentKind::Text, None)
    );
    let cut_char = check(&"é".repeat(5000).into_bytes(), 2000);
    assert_eq!(cut_char.kind, AttachmentKind::Text, "a cut inside a character at the probe end");
    let binary = check(b"\x7fELF\x02\x01\x01\0", 2000);
    assert_eq!(
        (binary.media_type, binary.kind),
        ("application/octet-stream", AttachmentKind::Other)
    );
    assert_eq!((binary.sent, binary.reason), (None, None));
}
