use std::path::Path;

use pretty_assertions::assert_eq;

use super::*;

/// One packet as Ghostty writes it: `keys`, then `payload` after a `;` when it has one.
fn packet(keys: &str, payload: &str) -> String {
    if payload.is_empty() {
        format!("\x1b]5522;{keys}\x1b\\")
    } else {
        format!("\x1b]5522;{keys};{payload}\x1b\\")
    }
}

fn encode(bytes: &[u8]) -> String {
    Base64Bytes::encode(bytes)
}

/// A paste event of a clipboard with `types`.
fn event(types: &str) -> String {
    let listing = encode(format!("{types}\n").as_bytes());
    [
        packet("type=read:status=OK:pw=secret22", ""),
        packet("type=read:status=DATA:mime=Lg==:pw=secret22", &listing),
        packet("type=read:status=DONE:pw=secret22", ""),
    ]
    .concat()
}

/// A data packet of `mime` with `bytes`.
fn data(mime: &str, bytes: &[u8]) -> String {
    packet(&format!("type=read:status=DATA:mime={}", encode(mime.as_bytes())), &encode(bytes))
}

/// What a read that ended with `end` got, with the key `k` typed during it.
fn got_end(end: End) -> Got {
    Got { end, typed: b"k".to_vec() }
}

/// The answer for `got` in `clips` of the shell `shell`, at the epoch, with the glyphs
/// of a UTF-8 locale.
fn answered(got: Got, clips: &Path, shell: u32) -> Answer {
    answer(got, clips, shell, SystemTime::UNIX_EPOCH, &Glyphs::UNICODE)
}

/// Feeds `stream` to a new reply in pieces of `step` bytes, and gives how it ended.
fn reply(image: bool, limit: u64, stream: &[u8], step: usize) -> (Option<End>, Vec<u8>) {
    let image = image.then_some(MediaType::Png);
    let mut reply = Reply::new(image, limit, Asks::CanWait);
    let mut packets = Packets::default();
    for piece in stream.chunks(step) {
        let mut other = Vec::new();
        for found in packets.feed(piece, &mut other).unwrap() {
            if let Next::Ended(end) = reply.packet(&found) {
                reply.typed_after(&other);
                return (Some(end), reply.typed);
            }
        }
        if let Next::Ended(end) = reply.keys(&other, true) {
            return (Some(end), reply.typed);
        }
    }
    (None, reply.typed)
}

#[test]
fn an_event_gives_its_password_its_location_and_its_types() {
    let parsed = Event::parse(&event("image/png text/plain TEXT"));
    assert_eq!(parsed.password, "secret22");
    assert_eq!(parsed.location, None);
    assert_eq!(parsed.image(), Some(MediaType::Png));
    assert!(parsed.text());

    let primary = packet("type=read:status=OK:loc=primary:pw=p2", "");
    assert_eq!(Event::parse(&primary).location.as_deref(), Some("primary"));
    let denied = Event::parse(&packet("type=read:status=EPERM", ""));
    assert_eq!(denied.error.as_deref(), Some("EPERM"));
}

#[test]
fn the_best_image_type_wins_and_the_read_asks_for_it_and_the_text_at_once() {
    let parsed = Event::parse(&event("image/gif text/plain image/jpeg"));
    assert_eq!(parsed.image(), Some(MediaType::Jpeg));
    let request = parsed.request(&["image/jpeg", TEXT_TYPE]);
    let expected = format!(
        "\x1b]5522;type=read:pw=secret22:name=UGFzdGUgZXZlbnQ=;{}\x1b\\",
        encode(b"image/jpeg text/plain")
    );
    assert_eq!(String::from_utf8(request).unwrap(), expected);
}

#[test]
fn packets_split_in_any_piece_keep_the_keys_around_them() {
    let stream = format!("ab{}cd\x1b]55", data("image/png", b"\x89PNG"));
    for step in 1..stream.len() {
        let mut packets = Packets::default();
        let (mut found, mut other) = (Vec::new(), Vec::new());
        for piece in stream.as_bytes().chunks(step) {
            found.extend(packets.feed(piece, &mut other).unwrap());
        }
        other.extend(packets.rest());
        assert_eq!(found.len(), 1, "step {step}");
        assert_eq!(found[0].data().unwrap(), b"\x89PNG");
        assert_eq!(other, b"abcd\x1b]55", "step {step}");
    }
}

#[test]
fn a_packet_that_never_ends_is_broken() {
    let mut packets = Packets::default();
    let long = format!("\x1b]5522;type=read;{}", "A".repeat(PACKET_MAX));
    assert_eq!(packets.feed(long.as_bytes(), &mut Vec::new()), Err(Broken));
}

#[test]
fn an_image_reply_gives_the_image_and_the_keys_typed_during_it() {
    let stream = [
        packet("type=read:status=OK", ""),
        data("image/png", b"\x89PNG"),
        "typed".to_owned(),
        data("image/png", b"rest"),
        data("text/plain", b"also text"),
        packet("type=read:status=DONE", ""),
        "more".to_owned(),
    ]
    .concat();
    let image = Some(End::Image { media: MediaType::Png, bytes: b"\x89PNGrest".to_vec() });
    let (end, typed) = reply(true, 100, stream.as_bytes(), stream.len());
    assert_eq!((end, typed), (image.clone(), b"typedmore".to_vec()));
    // NOTE: in pieces, a key after the reply in a later read stays in the terminal.
    let (end, typed) = reply(true, 100, stream.as_bytes(), 7);
    assert_eq!(end, image);
    assert!(typed.starts_with(b"typed"), "{typed:?}");
}

#[test]
fn a_text_reply_gives_the_text_and_one_with_nothing_says_so() {
    let text = [data("text/plain", b"hello"), packet("type=read:status=DONE", "")].concat();
    assert_eq!(reply(true, 100, text.as_bytes(), 64).0, Some(End::Text(b"hello".to_vec())));
    let empty = packet("type=read:status=DONE", "");
    assert_eq!(reply(false, 100, empty.as_bytes(), 64).0, Some(End::Nothing));
}

#[test]
fn a_listed_image_with_no_data_says_that_ghostty_sent_none() {
    let empty = [packet("type=read:status=OK", ""), packet("type=read:status=DONE", "")].concat();
    let (end, _) = reply(true, 100, empty.as_bytes(), 64);
    assert_eq!(end, Some(End::NoImageData));
    let state = tempfile::tempdir().unwrap();
    let answer = answered(got_end(End::NoImageData), state.path(), 1);
    assert_eq!(answer.kind, Kind::Error);
    assert_eq!(
        String::from_utf8(answer.text).unwrap(),
        "efr: Ghostty sent no data for the image on the clipboard. Nothing was added."
    );
}

#[test]
fn an_image_over_the_limit_is_read_to_its_end_and_dropped() {
    let stream = [
        data("image/png", &[1; 60]),
        data("image/png", &[2; 60]),
        data("image/png", &[3; 60]),
        packet("type=read:status=DONE", ""),
    ]
    .concat();
    let (end, _) = reply(true, 100, stream.as_bytes(), 64);
    assert_eq!(end, Some(End::TooLarge { bytes: 180, limit: 100 }));
}

#[test]
fn an_error_status_after_the_limit_still_names_the_size() {
    let stream = [
        data("image/png", &[1; 60]),
        data("image/png", &[2; 60]),
        packet("type=read:status=EIO", ""),
    ]
    .concat();
    let (end, _) = reply(true, 100, stream.as_bytes(), 64);
    assert_eq!(end, Some(End::TooLarge { bytes: 120, limit: 100 }));
}

#[test]
fn an_error_status_says_what_failed() {
    let denied = packet("type=read:status=EPERM", "");
    assert_eq!(reply(true, 100, denied.as_bytes(), 64).0, Some(End::Denied));
    let primary = packet("type=read:status=ENOSYS", "");
    assert_eq!(reply(true, 100, primary.as_bytes(), 64).0, Some(End::NoPrimary));
    let io = packet("type=read:status=EIO", "");
    assert_eq!(reply(true, 100, io.as_bytes(), 64).0, Some(End::Failed(Failure::Stopped)));
    let bad = packet("type=read:status=DATA:mime=aW1hZ2UvcG5n", "!!");
    assert_eq!(reply(true, 100, bad.as_bytes(), 64).0, Some(End::Failed(Failure::Stopped)));
}

#[test]
fn a_deny_at_once_is_the_policy_and_a_later_one_or_one_in_the_wait_is_a_person() {
    let fast = POLICY_DENY - Duration::from_millis(1);
    assert_eq!(denied_by(End::Denied, false, fast), End::Denied);
    assert_eq!(denied_by(End::Denied, false, POLICY_DENY), End::DeniedInDialog);
    assert_eq!(denied_by(End::Denied, true, Duration::ZERO), End::DeniedInDialog);
    assert_eq!(denied_by(End::Nothing, true, POLICY_DENY), End::Nothing);

    let state = tempfile::tempdir().unwrap();
    let person = answered(got_end(End::DeniedInDialog), state.path(), 1);
    assert_eq!(person.kind, Kind::Error, "the paste stays on");
    assert_eq!(
        String::from_utf8(person.text).unwrap(),
        "efr: Ghostty denied the clipboard read. Nothing was added. To allow it for good: \
         clipboard-read = allow in the Ghostty config."
    );
    assert_eq!(answered(got_end(End::Denied), state.path(), 1).kind, Kind::Off);
}

#[test]
fn ctrl_c_drops_the_rest_and_a_second_one_ends_the_drain() {
    let stream = [data("image/png", b"png"), "\x03".to_owned(), data("image/png", b"x")].concat();
    assert_eq!(reply(true, 100, stream.as_bytes(), 64).0, None, "the drain goes on");
    let twice = [stream, "\x03".to_owned()].concat();
    assert_eq!(reply(true, 100, twice.as_bytes(), 64).0, Some(End::Failed(Failure::Stopped)));
}

#[test]
fn the_deadlines_name_what_happened() {
    let mut reply = Reply::new(Some(MediaType::Png), 100, Asks::CanWait);
    assert_eq!(reply.wait(Duration::ZERO, false), FIRST_BYTE);
    assert_eq!(reply.wait(Duration::from_secs(1), false), Duration::from_secs(2));
    assert_eq!(reply.wait(Duration::from_secs(5), true), GAP);
    assert_eq!(reply.wait(Duration::from_millis(29_500), true), Duration::from_millis(500));
    assert_eq!(reply.quiet(Duration::from_secs(3), false), End::Waiting, "the dialog can be open");
    assert_eq!(reply.quiet(Duration::from_secs(4), true), End::Failed(Failure::Stopped));
    assert_eq!(reply.quiet(TOTAL, true), End::Failed(Failure::TooLong));

    reply.too_long();
    assert_eq!(reply.wait(TOTAL, true), QUIET, "the drain waits for quiet");
    assert_eq!(reply.quiet(TOTAL, true), End::Failed(Failure::TooLong));
}

/// A plugin of 0.0.16 in a shell that stayed open across the update knows no `wait`
/// and passes no `--can-wait`: no first byte in 3 s fails the read, as it did then, so
/// that plugin says so and counts the failure.
#[test]
fn a_read_for_a_plugin_that_cannot_wait_fails_with_no_first_byte() {
    let mut reply = Reply::new(Some(MediaType::Png), 100, Asks::Never);
    assert_eq!(reply.wait(Duration::ZERO, false), FIRST_BYTE);
    let failed = Failure::NoFirstByte(FIRST_BYTE);
    assert_eq!(reply.quiet(FIRST_BYTE, false), End::Failed(failed));
    assert_eq!(
        failed.text(),
        "efr: the terminal sent no clipboard data in 3 s. Nothing was added."
    );
}

#[test]
fn the_wait_for_the_dialog_lasts_two_minutes_and_then_the_reply_has_its_deadlines() {
    let mut reply = Reply::new(Some(MediaType::Png), 100, Asks::Waits);
    assert_eq!(reply.wait(Duration::ZERO, false), DIALOG);
    assert_eq!(reply.wait(Duration::from_secs(100), false), Duration::from_secs(20));
    assert_eq!(reply.quiet(DIALOG, false), End::Failed(Failure::NoFirstByte(DIALOG)));
    assert_eq!(reply.wait(Duration::ZERO, true), GAP, "the reply started");
    assert_eq!(reply.quiet(TOTAL, true), End::Failed(Failure::TooLong));
}

#[test]
fn ctrl_c_gives_up_the_wait_for_the_dialog_and_keeps_the_keys_before_it() {
    let mut reply = Reply::new(Some(MediaType::Png), 100, Asks::Waits);
    assert_eq!(reply.keys(b"ab\x03c", false), Next::Ended(End::GaveUp));
    assert_eq!(reply.typed, b"ab");
    // In the reply Ctrl+C drops the rest, as in each read.
    let mut reply = Reply::new(Some(MediaType::Png), 100, Asks::Waits);
    assert_eq!(reply.keys(b"\x03", true), Next::Read);
    assert_eq!(reply.dropping, Some(Dropping::Failed(Failure::Stopped)));
}

#[test]
fn a_lone_esc_waits_for_more_and_a_packet_in_progress_is_one() {
    let mut packets = Packets::default();
    let mut other = Vec::new();
    assert!(packets.feed(b"\x1b", &mut other).unwrap().is_empty());
    assert!(packets.holds_esc() && !packets.in_packet() && other.is_empty());
    packets.feed(b"]5522;type=read:status=OK", &mut other).unwrap();
    assert!(!packets.holds_esc() && packets.in_packet());
    // An Esc with another key after it is a key, such as an arrow.
    let mut packets = Packets::default();
    packets.feed(b"\x1b[A", &mut other).unwrap();
    assert!(!packets.holds_esc() && !packets.in_packet());
    assert_eq!(other, b"\x1b[A");
}

#[test]
fn the_texts_of_the_deadlines_name_their_seconds() {
    assert_eq!(
        Failure::NoFirstByte(DIALOG).text(),
        "efr: the terminal sent no clipboard data in 120 s. Nothing was added."
    );
    assert_eq!(
        Failure::TooLong.text(),
        "efr: the clipboard read took more than 30 s. Nothing was added."
    );
}

#[test]
fn the_wait_text_is_the_board_row_with_the_separator_of_the_locale() {
    let state = tempfile::tempdir().unwrap();
    let wait =
        |glyphs| answer(got_end(End::Waiting), state.path(), 1, SystemTime::UNIX_EPOCH, glyphs);
    let unicode = wait(&Glyphs::UNICODE);
    assert_eq!(unicode.kind, Kind::Wait);
    assert_eq!(
        String::from_utf8(unicode.text).unwrap(),
        "efr: waiting for Ghostty: allow the clipboard read in its dialog \u{b7} esc gives up"
    );
    let ascii = String::from_utf8(wait(&Glyphs::ASCII).text).unwrap();
    assert!(ascii.ends_with("in its dialog - esc gives up"), "{ascii}");
    let gave_up = answered(got_end(End::GaveUp), state.path(), 1);
    assert_eq!(gave_up.bytes(), b"none\0\0k");
}

/// LN7-Attach frames 9 to 16: the wait row and the denied row under the prompt, at 100
/// and 60 columns, with colour and with NO_COLOR. zle shows the text as one line that
/// the terminal breaks at its width, so each row but the last fills the width, and the
/// rows joined are the text. The board draws the rows muted; zle shows them in the text
/// colour (R1-9), so the test compares the text only.
#[test]
fn the_wait_row_and_the_denied_row_are_ln7_attach() {
    let waiting = waiting(&Glyphs::UNICODE);
    for number in 9..=16 {
        let frame = efr_test_support::design::Frame::load("LN7-Attach", number).unwrap();
        let text = if number <= 12 { waiting.as_str() } else { DENIED_IN_DIALOG };
        let texts = frame.texts();
        let first = frame.row("efr: ").unwrap();
        let rows: Vec<&str> =
            texts[first..].iter().copied().take_while(|row| !row.is_empty()).collect();
        let (last, full) = rows.split_last().unwrap();
        for row in full {
            assert_eq!(row.chars().count(), usize::from(frame.cols), "frame {number}: {row}");
        }
        assert!(last.chars().count() <= usize::from(frame.cols), "frame {number}: {last}");
        assert_eq!(rows.concat(), text, "frame {number}");
    }
}

#[test]
fn the_plugin_shows_the_same_text_when_efr_clip_gives_no_answer() {
    let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell/zsh/efr.plugin.zsh");
    let plugin = std::fs::read_to_string(plugin).unwrap();
    assert!(plugin.contains(&format!("typeset -g _efr_clip_stopped='{STOPPED}'")));
}

#[test]
fn an_answer_is_its_kind_its_text_and_the_typed_keys_with_no_nul_in_the_text() {
    let answer = Answer { kind: Kind::Text, text: b"a\0b".to_vec(), typed: b"xy".to_vec() };
    assert_eq!(answer.bytes(), b"text\0ab\0xy");
    let drained = Answer { kind: Kind::Drained, text: Vec::new(), typed: Vec::new() };
    assert_eq!(drained.bytes(), b"\0\0");
}

/// The clip files of `dir`, by name.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn an_image_and_a_long_text_become_clip_files_of_the_shell() {
    let state = tempfile::tempdir().unwrap();
    let clips = state.path().join(CLIPS_DIR);

    let image = End::Image { media: MediaType::Png, bytes: b"png".to_vec() };
    let image = answered(got_end(image), &clips, 42);
    let path = std::fs::canonicalize(&clips).unwrap().join("42.1.png");
    assert_eq!(
        (image.kind, image.text.clone(), image.typed),
        (Kind::File, path.clone().into_os_string().into_encoded_bytes(), b"k".to_vec())
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"png");
    let mode = |path: &Path| {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    };
    assert_eq!((mode(&path), mode(&clips)), (0o600, 0o700));

    let long = End::Text(vec![b'x'; TEXT_IN_LINE_MAX + 1]);
    assert_eq!(answered(got_end(long), &clips, 42).kind, Kind::File);
    let short = answered(got_end(End::Text(b"hi".to_vec())), &clips, 42);
    assert_eq!((short.kind, short.text), (Kind::Text, b"hi".to_vec()));
    assert_eq!(names(&clips), ["42.1.png", "42.2.txt"]);
}

#[test]
fn a_shell_keeps_at_most_ten_clip_files_and_the_oldest_goes() {
    let state = tempfile::tempdir().unwrap();
    let clips = state.path().join(CLIPS_DIR);
    // NOTE: the files are written now, at about the time of the new dir.
    let now = std::fs::metadata(state.path()).unwrap().modified().unwrap();
    for _ in 0..12 {
        write_clip(&clips, 7, "png", b"x", now).unwrap();
    }
    write_clip(&clips, 8, "png", b"y", now).unwrap();
    let names = names(&clips);
    assert_eq!(names.len(), CLIPS_PER_SHELL + 1);
    assert!(!names.contains(&"7.1.png".to_owned()) && !names.contains(&"7.2.png".to_owned()));
    assert!(names.contains(&"7.12.png".to_owned()) && names.contains(&"8.1.png".to_owned()));

    let next_day = now + CLIP_MAX_AGE + Duration::from_secs(1);
    write_clip(&clips, 9, "png", b"z", next_day).unwrap();
    assert_eq!(self::names(&clips), ["9.1.png"], "a clip of a day ago goes");
}

#[test]
fn a_shell_without_clip_files_starts_at_one() {
    let state = tempfile::tempdir().unwrap();
    let clips = state.path().join(CLIPS_DIR);
    let path = write_clip(&clips, 3, "gif", b"g", SystemTime::UNIX_EPOCH).unwrap();
    assert_eq!(path.file_name().unwrap(), "3.1.gif");
}

#[test]
fn a_size_note_names_the_limit_in_the_number_of_its_key() {
    let state = tempfile::tempdir().unwrap();
    let got = Got { end: End::TooLarge { bytes: 34_000_000, limit: 20 * MIB }, typed: Vec::new() };
    let answer = answered(got, state.path(), 1);
    assert_eq!(answer.kind, Kind::Error);
    assert_eq!(
        String::from_utf8(answer.text).unwrap(),
        "efr: the clipboard image is 34 MB. The limit is 20 MB (attachments.max_file_mib). \
         Nothing was added."
    );
}
