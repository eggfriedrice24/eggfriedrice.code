//! The chip rows of the attachments of a prompt, and the row of the attachments that
//! efrd stops to send (TM-Attach 2 and 9, LN7-Attach).
//!
//! ```text
//! @ image shot.png 1920x1080 2.1 MB, pdf report.pdf 3.4 MB, text data.csv 48 KB
//!
//! @ image shot.png 2.1 MB as a path · broken image
//! @ image pano.png 30000x4000 41 MB
//!   as a path · too many pixels
//! @ pdf manual.pdf 18 MB as a path · over 5 MiB
//!
//! not sent: shot.png. The provider refused it; the model gets the path.
//! ```
//!
//! The chip rows are event rows, as the `↪` and `⇄` rows are, all in `muted`: the mark
//! `@`, then one chip for each attachment: its kind, its name and its size, an image
//! with its pixels before its size. The name is an OSC 8 `file://` link to the copy of
//! the file, in `link`. A file that the model gets as a path says `as a path`, and then
//! why after ` · ` when the event or the turn says why (LN7-Attach).
//!
//! When a chip says why, each file has its own `@` row, in the order of the prompt (the
//! frame "The reason of as a path"). Else the chips are one row with `, ` between them
//! (the frame "Several files"). A chip never breaks inside its kind, its name or its
//! size: a comma row that is wider than its room breaks between two chips, and a row of
//! one file breaks before `as a path`. Each next row starts 2 columns in. A chip that is
//! wider than the room alone wraps where the terminal wraps it. Off a terminal no row
//! breaks.

use std::collections::HashMap;

use efr_protocol::{Attachment, AttachmentId, AttachmentKind, AttachmentReason, WithheldReason};
use efr_render::{RenderOptions, WidthMethod, file_url_exact, text_width};
use efr_stdx::text::{MIB, byte_size};

use super::{Pieces, Tone, hyperlink, lane_room, one_line, paint};

/// The mark at the start of the chip row: the sign that the user types.
const MARK: &str = "@";

/// The words of a chip whose file the model gets as a path.
const AS_A_PATH: &str = "as a path";

/// The start of a row that goes on after a break: 2 columns in from the mark.
const GOES_ON: &str = "  ";

/// The chip rows of `attachments`, each with its newline: `unread` names those that the
/// turn's model does not read as content. `links` is false where a `file://` link
/// cannot open the file, such as an `efr` that runs over SSH. `options` are the options
/// of the lane, whose room the rows fit.
pub(crate) fn chip_rows(
    attachments: &[Attachment],
    unread: &[AttachmentId],
    links: bool,
    options: &RenderOptions,
) -> String {
    let links = links && options.is_terminal() && options.hyperlinks();
    let separator = options.glyphs().separator;
    let chips: Vec<Chip<'_>> = attachments
        .iter()
        .map(|attachment| Chip::of(attachment, unread.contains(&attachment.id), links, separator))
        .collect();
    let room = lane_room(options);
    let method = options.width_method();
    let rows = if chips.iter().any(|chip| chip.says_why) {
        file_rows(&chips, room, method)
    } else {
        comma_rows(&chips, room, method)
    };
    let mut out = String::new();
    for row in &rows {
        paint_row(&mut out, row, options);
        out.push('\n');
    }
    out
}

/// One chip: its words before the name, the name with the copy that it links to, and
/// its words after the name.
#[derive(Debug)]
struct Chip<'a> {
    /// The kind, such as `image`.
    kind: &'static str,
    /// The name, safe to print.
    name: String,
    /// The copy that the name links to.
    link: Option<&'a str>,
    /// The pixels of an image and the size.
    size: String,
    /// `as a path`, with ` · ` and why when the chip says why.
    path: Option<String>,
    /// True when the chip says why its file goes as a path.
    says_why: bool,
}

impl<'a> Chip<'a> {
    /// The chip of `attachment`, which the turn's model does not read as content when
    /// `unread`.
    fn of(attachment: &'a Attachment, unread: bool, links: bool, separator: &str) -> Self {
        let size = match attachment.kind {
            AttachmentKind::Image { width, height } => {
                format!("{width}x{height} {}", byte_size(attachment.bytes))
            }
            _ => byte_size(attachment.bytes),
        };
        let as_path = unread || goes_as_path(attachment) || attachment.reason.is_some();
        let words = why(attachment, unread);
        let says_why = words.is_some();
        let path = as_path.then(|| match words {
            Some(words) => format!("{AS_A_PATH} {separator} {words}"),
            None => AS_A_PATH.to_owned(),
        });
        Chip {
            kind: kind_word(attachment),
            name: one_line(&attachment.name),
            link: attachment.copy.as_ref().filter(|_| links).and_then(|copy| copy.to_str()),
            size,
            path,
            says_why,
        }
    }

    /// The width of the whole chip, with its `as a path`.
    fn width(&self, method: WidthMethod) -> usize {
        let path = self.path.as_ref().map_or(0, |path| 1 + text_width(path, method));
        text_width(self.kind, method)
            + 1
            + text_width(&self.name, method)
            + 1
            + text_width(&self.size, method)
            + path
    }
}

/// A piece of a chip row.
#[derive(Debug)]
enum Piece<'c> {
    /// Text in `muted`.
    Muted(String),
    /// The name of a chip, a link when it has a copy to link to.
    Name(&'c Chip<'c>),
    /// The start of a row that goes on, with no colour.
    GoesOn,
}

/// The rows of `chips` when a chip says why: one `@` row for each file, which breaks
/// before `as a path` when it is wider than `room`.
fn file_rows<'c>(chips: &'c [Chip<'c>], room: usize, method: WidthMethod) -> Vec<Vec<Piece<'c>>> {
    let mark = text_width(MARK, method) + 1;
    let mut rows = Vec::new();
    for chip in chips {
        let mut row = vec![Piece::Muted(format!("{MARK} "))];
        head(&mut row, chip);
        if let Some(path) = &chip.path {
            if mark.saturating_add(chip.width(method)) > room {
                rows.push(row);
                row = vec![Piece::GoesOn, Piece::Muted(path.clone())];
            } else {
                row.push(Piece::Muted(format!(" {path}")));
            }
        }
        rows.push(row);
    }
    rows
}

/// The rows of `chips` when no chip says why: one `@` row with `, ` between the chips,
/// which breaks between two chips when it is wider than `room`.
fn comma_rows<'c>(chips: &'c [Chip<'c>], room: usize, method: WidthMethod) -> Vec<Vec<Piece<'c>>> {
    let mut rows = Vec::new();
    let mut row = vec![Piece::Muted(format!("{MARK} "))];
    let mut used = text_width(MARK, method) + 1;
    for (at, chip) in chips.iter().enumerate() {
        // NOTE: the comma after a chip that is not the last stands on its row.
        let comma = usize::from(at + 1 < chips.len());
        let width = chip.width(method) + comma;
        if at > 0 {
            if used.saturating_add(1 + width) > room {
                rows.push(std::mem::take(&mut row));
                row.push(Piece::GoesOn);
                used = GOES_ON.len();
            } else {
                row.push(Piece::Muted(" ".to_owned()));
                used += 1;
            }
        }
        head(&mut row, chip);
        if let Some(path) = &chip.path {
            row.push(Piece::Muted(format!(" {path}")));
        }
        if comma == 1 {
            row.push(Piece::Muted(",".to_owned()));
        }
        used = used.saturating_add(width);
    }
    rows.push(row);
    rows
}

/// Adds the kind, the name and the size of `chip` to `row`.
fn head<'c>(row: &mut Vec<Piece<'c>>, chip: &'c Chip<'c>) {
    row.push(Piece::Muted(format!("{} ", chip.kind)));
    row.push(Piece::Name(chip));
    row.push(Piece::Muted(format!(" {}", chip.size)));
}

/// Paints `row` onto `out`: the muted text next to each other as one, and a name with a
/// copy as a link.
fn paint_row(out: &mut String, row: &[Piece<'_>], options: &RenderOptions) {
    let mut muted = String::new();
    for piece in row {
        match piece {
            Piece::Muted(text) => muted.push_str(text),
            Piece::Name(Chip { name, link: None, .. }) => muted.push_str(name),
            Piece::Name(Chip { name, link: Some(copy), .. }) => {
                out.push_str(&paint(&std::mem::take(&mut muted), Tone::Dim, options));
                let painted = paint(name, Tone::Link, options);
                out.push_str(&hyperlink(&file_url_exact(copy), &painted));
            }
            Piece::GoesOn => out.push_str(GOES_ON),
        }
    }
    out.push_str(&paint(&muted, Tone::Dim, options));
}

/// Why `attachment` goes as a path: the words of the reason on its event, else, for a
/// file that efrd sends as content but that the turn's model does not read (`unread`),
/// the words of its kind, such as `the model reads no images`.
fn why(attachment: &Attachment, unread: bool) -> Option<String> {
    match attachment.reason {
        Some(reason) => reason.words(attachment.reason_limit),
        None if unread && attachment.sent.is_some() => {
            efr_protocol::unread_words(attachment.kind).map(str::to_owned)
        }
        None => None,
    }
}

/// The kind of a chip: `image`, `pdf`, `text`, else `file`. A broken image has the kind
/// `other` on its event, because its header is not to be trusted, but its chip says
/// `image`.
fn kind_word(attachment: &Attachment) -> &'static str {
    match attachment.kind {
        AttachmentKind::Image { .. } => "image",
        _ if attachment.reason == Some(AttachmentReason::BrokenImage) => "image",
        AttachmentKind::Pdf { .. } => "pdf",
        AttachmentKind::Text => "text",
        _ => "file",
    }
}

/// True for an image or a PDF that efrd sends no form of: the intake made no blob of
/// it, so every model gets its path.
fn goes_as_path(attachment: &Attachment) -> bool {
    matches!(attachment.kind, AttachmentKind::Image { .. } | AttachmentKind::Pdf { .. })
        && attachment.sent.is_none()
}

/// The size limit of one file, `bytes`, in the unit of `attachments.max_file_mib`, so
/// 50 MiB reads `50 MB` and not `52 MB`; a limit that is no whole MiB as a size.
pub(crate) fn file_limit(bytes: u64) -> String {
    if bytes.is_multiple_of(MIB) { format!("{} MB", bytes / MIB) } else { byte_size(bytes) }
}

/// What a view or a transcript knows of the attachments of a conversation: the name
/// and the kind of each one that it saw, for the row of those that efrd stops to send.
#[derive(Debug, Default)]
pub(crate) struct Known(HashMap<AttachmentId, (String, AttachmentKind)>);

impl Known {
    /// Keeps the names and the kinds of `attachments`.
    pub(crate) fn add(&mut self, attachments: &[Attachment]) {
        for attachment in attachments {
            self.0.insert(attachment.id.clone(), (attachment.name.clone(), attachment.kind));
        }
    }

    /// The row of an `attachments_withheld` of `ids` for `reason`: `not sent: shot.png.
    /// The provider refused it; the model gets the path.` in `warning`, or `not sent from
    /// now on: 46 older images. The request had too many; the model gets the paths.` in
    /// `muted`. An attachment that this view did not see stands as its id.
    pub(crate) fn withheld(&self, ids: &[AttachmentId], reason: WithheldReason) -> Pieces {
        let many = ids.len() > 1;
        let (it, path) = if many { ("them", "paths") } else { ("it", "path") };
        match reason {
            WithheldReason::Budget => {
                let images = ids.iter().all(|id| {
                    self.0
                        .get(id)
                        .is_none_or(|(_, kind)| matches!(kind, AttachmentKind::Image { .. }))
                });
                let what = match (images, many) {
                    (true, true) => "images",
                    (true, false) => "image",
                    (false, true) => "files",
                    (false, false) => "file",
                };
                let text = format!(
                    "not sent from now on: {} older {what}. The request had too many; the model gets the {path}.",
                    ids.len()
                );
                vec![(text, Tone::Dim)]
            }
            WithheldReason::Refused => {
                let text = format!(
                    "not sent: {}. The provider refused {it}; the model gets the {path}.",
                    self.names(ids)
                );
                vec![(text, Tone::Attention)]
            }
            _ => {
                let text = format!(
                    "not sent from now on: {}; the model gets the {path}.",
                    self.names(ids)
                );
                vec![(text, Tone::Dim)]
            }
        }
    }

    /// The names of `ids`, safe to print, with `, ` between them.
    fn names(&self, ids: &[AttachmentId]) -> String {
        let names: Vec<String> = ids
            .iter()
            .map(|id| match self.0.get(id) {
                Some((name, _)) => one_line(name),
                None => id.to_string(),
            })
            .collect();
        names.join(", ")
    }
}

#[cfg(test)]
mod tests;
