use std::path::PathBuf;

use efr_protocol::{
    Attachment, AttachmentId, AttachmentKind, AttachmentOrigin, AttachmentReason, SentForm,
    WithheldReason,
};
use efr_render::RenderOptions;
use efr_test_support::design::{Depth, Frame, assert_rows};
use pretty_assertions::assert_eq;

use super::{Known, chip_rows};
use crate::format::{LANE, Tone, lane_options, lane_rows};
use crate::testing::{bare, design_options};

fn id(n: u32) -> AttachmentId {
    format!("a{n}").parse().unwrap()
}

/// An attachment `a<n>` named `name` of `bytes` and `kind`, with its copy, sent as
/// content when it is an image or a PDF.
fn attachment(n: u32, name: &str, bytes: u64, kind: AttachmentKind) -> Attachment {
    let sent = matches!(kind, AttachmentKind::Image { .. } | AttachmentKind::Pdf { .. })
        .then(|| SentForm { media_type: "image/png".to_owned(), bytes, width: None, height: None });
    Attachment {
        name: name.to_owned(),
        bytes,
        kind,
        origin: AttachmentOrigin::Path { path: PathBuf::from(format!("/home/you/p/app/{name}")) },
        copy: Some(PathBuf::from(format!(
            "/home/you/.local/share/efr/scratch/s/attachments/a{n}-{name}"
        ))),
        sent,
        ..efr_test_support::attachments::image(n, 1, 1)
    }
}

fn image(n: u32, name: &str, bytes: u64, width: u32, height: u32) -> Attachment {
    attachment(n, name, bytes, AttachmentKind::Image { width, height })
}

/// The ten files of TM-Attach 2c.
fn ten() -> Vec<Attachment> {
    let text = |n, name, bytes| attachment(n, name, bytes, AttachmentKind::Text);
    vec![
        image(1, "home.png", 1_100_000, 1170, 2532),
        image(2, "login.png", 980_000, 1170, 2532),
        image(3, "settings.png", 1_200_000, 1170, 2532),
        attachment(4, "report.pdf", 3_400_000, AttachmentKind::Pdf { pages: Some(12) }),
        text(5, "data.csv", 48_000),
        text(6, "schema.sql", 12_000),
        text(7, "error.log", 210_000),
        text(8, "theme.json", 4_000),
        image(9, "logo.png", 88_000, 512, 512),
        text(10, "notes.md", 6_000),
    ]
}

fn terminal(width: u16) -> RenderOptions {
    RenderOptions::new(width).with_terminal(true)
}

/// `attachment` with no form that a model gets, for `reason` with `limit`.
fn as_path(mut attachment: Attachment, reason: AttachmentReason, limit: Option<u64>) -> Attachment {
    attachment.sent = None;
    attachment.reason = Some(reason);
    attachment.reason_limit = limit;
    attachment
}

/// The four files of LN7-Attach "The reason of as a path", after G2: a broken image,
/// an image with too many pixels, a locked PDF and a PDF over 5 MiB, with no copy to
/// link to.
fn four_reasons() -> Vec<Attachment> {
    let pdf = |n, name, bytes| attachment(n, name, bytes, AttachmentKind::Pdf { pages: None });
    no_copies(vec![
        as_path(
            attachment(1, "shot.png", 2_100_000, AttachmentKind::Other),
            AttachmentReason::BrokenImage,
            None,
        ),
        as_path(pano(2), AttachmentReason::TooManyPixels, None),
        as_path(pdf(3, "contract.pdf", 1_300_000), AttachmentReason::PdfLocked, None),
        as_path(pdf(4, "manual.pdf", 18_000_000), AttachmentReason::PdfTooLarge, Some(5 << 20)),
    ])
}

/// The three files of LN7-Attach "Several files", with no copy to link to: one with
/// too many pixels.
fn several() -> Vec<Attachment> {
    no_copies(vec![
        image(1, "shot.png", 2_100_000, 1920, 1080),
        attachment(2, "report.pdf", 3_400_000, AttachmentKind::Pdf { pages: Some(12) }),
        as_path(pano(3), AttachmentReason::TooManyPixels, None),
    ])
}

/// The image `pano.png` of LN7-Attach as `a<n>`: 30000x4000 pixels, 41 MB.
fn pano(n: u32) -> Attachment {
    image(n, "pano.png", 41_000_000, 30_000, 4_000)
}

/// `files` with no copy, so no name is a link.
fn no_copies(mut files: Vec<Attachment>) -> Vec<Attachment> {
    for file in &mut files {
        file.copy = None;
    }
    files
}

/// LN7-Attach frames 1 to 8 (with G2 and G3): the rows of the files that go as a path,
/// each with its reason, and of several files of which one has a reason, at 100 and 60
/// columns, in each depth. The rows are in the lane, 2 columns in.
#[test]
fn the_rows_of_files_with_a_reason_are_the_design() {
    for number in 1..=8 {
        let frame = Frame::load("LN7-Attach", number).unwrap();
        let files = if number <= 4 { four_reasons() } else { several() };
        let depths: &[Depth] = match frame.depth {
            Depth::NoColor => &[Depth::NoColor],
            _ => &[Depth::TrueColor, Depth::Ansi16],
        };
        for &depth in depths {
            let options = design_options(depth, frame.cols).with_terminal(true);
            let rows = chip_rows(&files, &[], true, &lane_options(&options));
            let out = lane_rows(&rows, LANE);
            let first = frame.row("@ image shot.png").unwrap();
            let last = first + out.lines().count() - 1;
            assert!(frame.texts()[last + 1].is_empty(), "frame {number}: rows after {last}");
            assert_rows(&frame, first..=last, &out, depth);
        }
    }
}

#[test]
fn a_chip_names_the_kind_the_name_and_the_size() {
    let three = [
        image(1, "shot.png", 2_100_000, 1920, 1080),
        attachment(2, "report.pdf", 3_400_000, AttachmentKind::Pdf { pages: None }),
        attachment(3, "data.csv", 48_000, AttachmentKind::Text),
        attachment(4, "core.bin", 512, AttachmentKind::Other),
    ];
    let row = chip_rows(&three, &[], true, &terminal(200));
    assert_eq!(
        bare(&row),
        "@ image shot.png 1920x1080 2.1 MB, pdf report.pdf 3.4 MB, text data.csv 48 KB,\n  \
         file core.bin 512 B\n"
    );
}

/// D24: with no reason the chips are one row with `, ` between them. A row wider than
/// its room breaks only between two chips, the comma stays on its row, and the next row
/// starts 2 columns in. Off a terminal it is one row.
#[test]
fn a_row_of_chips_breaks_only_between_two_chips() {
    let at_100 = "@ image home.png 1170x2532 1.1 MB, image login.png 1170x2532 980 KB,\n  \
         image settings.png 1170x2532 1.2 MB, pdf report.pdf 3.4 MB, text data.csv 48 KB,\n  \
         text schema.sql 12 KB, text error.log 210 KB, text theme.json 4.0 KB,\n  \
         image logo.png 512x512 88 KB, text notes.md 6.0 KB\n";
    assert_eq!(bare(&chip_rows(&ten(), &[], true, &terminal(98))), at_100);
    let at_60 = "@ image home.png 1170x2532 1.1 MB,\n  \
         image login.png 1170x2532 980 KB,\n  \
         image settings.png 1170x2532 1.2 MB,\n  \
         pdf report.pdf 3.4 MB, text data.csv 48 KB,\n  \
         text schema.sql 12 KB, text error.log 210 KB,\n  \
         text theme.json 4.0 KB, image logo.png 512x512 88 KB,\n  \
         text notes.md 6.0 KB\n";
    assert_eq!(bare(&chip_rows(&ten(), &[], true, &terminal(58))), at_60);
    let off = chip_rows(&ten(), &[], true, &RenderOptions::new(58).with_terminal(false));
    assert_eq!(off, at_100.replace(",\n  ", ", "));
}

/// A file with a reason gets its own row, as each file of the prompt does then. A
/// reason that this build does not know, and an event of an older efrd with no reason,
/// say only `as a path`. A reason with no limit has the words of no number.
#[test]
fn a_file_that_the_model_gets_as_a_path_says_why_when_its_event_says_it() {
    let mut old = attachment(3, "manual.pdf", 18_000_000, AttachmentKind::Pdf { pages: None });
    old.sent = None;
    let shot = image(1, "shot.png", 2_100_000, 1920, 1080);
    let row = chip_rows(&[old.clone(), shot.clone()], &[], true, &terminal(200));
    assert_eq!(bare(&row), "@ pdf manual.pdf 18 MB as a path, image shot.png 1920x1080 2.1 MB\n");

    let unknown = as_path(old.clone(), AttachmentReason::Unknown, None);
    let row = chip_rows(&[unknown, shot.clone()], &[], true, &terminal(200));
    assert_eq!(bare(&row), "@ pdf manual.pdf 18 MB as a path, image shot.png 1920x1080 2.1 MB\n");

    let large = as_path(old.clone(), AttachmentReason::PdfTooLarge, None);
    let pages = as_path(old, AttachmentReason::PdfTooManyPages, Some(100));
    let row = chip_rows(&[large, shot, pages], &[], true, &terminal(200));
    assert_eq!(
        bare(&row),
        "@ pdf manual.pdf 18 MB as a path · too large\n\
         @ image shot.png 1920x1080 2.1 MB\n\
         @ pdf manual.pdf 18 MB as a path · over 100 pages\n"
    );
}

/// T2: a file that efrd sends as content, but that the model of the turn does not read,
/// says which kind the model does not read. A text file that goes as a path says no
/// reason: it always goes so.
#[test]
fn a_file_that_the_model_of_the_turn_does_not_read_says_so() {
    let shot = image(1, "shot.png", 2_100_000, 1920, 1080);
    let report = attachment(2, "report.pdf", 3_400_000, AttachmentKind::Pdf { pages: Some(3) });
    let data = attachment(3, "data.csv", 48_000, AttachmentKind::Text);
    let row = chip_rows(&[shot, report, data], &[id(1), id(2), id(3)], true, &terminal(200));
    assert_eq!(
        bare(&row),
        "@ image shot.png 1920x1080 2.1 MB as a path · the model reads no images\n\
         @ pdf report.pdf 3.4 MB as a path · the model reads no PDF\n\
         @ text data.csv 48 KB as a path\n"
    );
}

/// A row of one file that is wider than the room breaks before `as a path`; a chip that
/// is wider than the room alone stays whole, for the terminal to wrap.
#[test]
fn a_row_of_one_file_breaks_before_as_a_path_and_never_inside_a_chip() {
    let pano = as_path(pano(2), AttachmentReason::TooManyPixels, None);
    let row = chip_rows(std::slice::from_ref(&pano), &[], false, &terminal(58));
    assert_eq!(bare(&row), "@ image pano.png 30000x4000 41 MB\n  as a path · too many pixels\n");
    let mut long = pano;
    long.name = format!("{}.png", "x".repeat(60));
    let row = chip_rows(&[long], &[], false, &terminal(58));
    let name = "x".repeat(60);
    assert_eq!(
        bare(&row),
        format!("@ image {name}.png 30000x4000 41 MB\n  as a path · too many pixels\n")
    );
}

#[test]
fn the_name_links_to_the_copy_only_where_a_link_can_open_it() {
    let shot = [image(1, "shot:12.png", 2_100_000, 1920, 1080)];
    let row = chip_rows(&shot, &[], true, &terminal(80).with_colour(efr_render::ColourMode::None));
    let url = "file:///home/you/.local/share/efr/scratch/s/attachments/a1-shot%3A12.png";
    assert!(row.contains(&format!("\x1b]8;;{url}\x1b\\")), "{row:?}");
    assert!(row.contains("\x1b]8;;\x1b\\"), "{row:?}");
    for (links, options) in [
        (false, terminal(80)),
        (true, terminal(80).with_hyperlinks(false)),
        (true, RenderOptions::new(80).with_terminal(false)),
    ] {
        let row = chip_rows(&shot, &[], links, &options);
        assert!(!row.contains("\x1b]8;"), "{row:?}");
        assert_eq!(bare(&row), "@ image shot:12.png 1920x1080 2.1 MB\n");
    }
}

#[test]
fn the_row_of_a_refusal_names_the_files_and_the_row_of_the_budget_counts_them() {
    let mut known = Known::default();
    known.add(&[
        image(1, "shot.png", 1, 1, 1),
        attachment(2, "report.pdf", 1, AttachmentKind::Pdf { pages: None }),
    ]);
    assert_eq!(
        known.withheld(&[id(1)], WithheldReason::Refused),
        [(
            "not sent: shot.png. The provider refused it; the model gets the path.".to_owned(),
            Tone::Attention
        )]
    );
    assert_eq!(
        known.withheld(&[id(1), id(7)], WithheldReason::Refused),
        [(
            "not sent: shot.png, a7. The provider refused them; the model gets the paths."
                .to_owned(),
            Tone::Attention
        )]
    );
    let older: Vec<AttachmentId> = (10..56).map(id).collect();
    assert_eq!(
        known.withheld(&older, WithheldReason::Budget),
        [(
            "not sent from now on: 46 older images. The request had too many; the model gets the paths."
                .to_owned(),
            Tone::Dim
        )]
    );
    assert_eq!(
        known.withheld(&[id(2)], WithheldReason::Budget),
        [("not sent from now on: 1 older file. The request had too many; the model gets the path.".to_owned(), Tone::Dim)]
    );
}

/// LN7-Attach: without colour the row is dim, as one run on each side of the name, and
/// the name is underlined while it is a link.
#[test]
fn without_colour_the_row_is_dim_and_a_link_is_underlined() {
    let big = as_path(
        attachment(1, "manual.pdf", 18_000_000, AttachmentKind::Pdf { pages: None }),
        AttachmentReason::PdfLocked,
        None,
    );
    let options = terminal(80).with_colour(efr_render::ColourMode::None);
    let row = chip_rows(&[big], &[], true, &options);
    let url = "file:///home/you/.local/share/efr/scratch/s/attachments/a1-manual.pdf";
    assert_eq!(
        row,
        format!(
            "\x1b[2m@ pdf \x1b[0m\x1b]8;;{url}\x1b\\\x1b[4mmanual.pdf\x1b[0m\x1b]8;;\x1b\\\
             \x1b[2m 18 MB as a path \u{b7} locked PDF\x1b[0m\n"
        )
    );
}
