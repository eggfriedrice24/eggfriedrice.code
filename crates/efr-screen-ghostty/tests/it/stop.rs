//! Ctrl+Z and `fg` of `efr` on libghostty-vt: the fixture of efr-cli
//! (`crates/efr-cli/tests/fixtures/stop/ctrl_z_and_fg.bin`; the efr-cli test
//! `follow::view::tests::stop` writes and checks it) holds the frames of a live zone
//! with a wrapped line, the bytes that `efr` writes before it stops, and the frame
//! after `fg`. The test plays them with the lines of the shell between them and checks
//! that no old row of the live zone stays above the shell's lines.

use std::path::Path;

use efr_screen::{Cursor, Screen as _, ScreenSink, Seq, ShellMarkScanner, Size};
use efr_screen_ghostty::GhosttyScreen;
use pretty_assertions::assert_eq;

/// A sink for a screen whose replies and notices nobody reads.
struct Quiet;

impl ScreenSink for Quiet {
    fn pty_reply(&mut self, _: &[u8]) {}
    fn bell(&mut self) {}
    fn title_changed(&mut self, _: &str) {}
}

/// The fields of the fixture: the size, the frames, the stop and the frame after `fg`.
fn fixture() -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../efr-cli/tests/fixtures/stop/ctrl_z_and_fg.bin");
    let bytes = std::fs::read(path).unwrap();
    String::from_utf8(bytes).unwrap().split('\0').map(str::to_owned).collect()
}

/// Feeds `text` as the terminal driver passes it on: each newline with a carriage
/// return before it (`ONLCR`).
fn feed(screen: &mut GhosttyScreen, text: &str) {
    let bytes = text.replace('\n', "\r\n").into_bytes();
    let marks = ShellMarkScanner::new().scan(&bytes, Seq::ZERO);
    screen.feed_marked(&bytes, Seq::ZERO, &marks, &mut Quiet);
}

fn lines(screen: &mut GhosttyScreen) -> Vec<String> {
    screen.text(1000).unwrap().text.lines().map(str::to_owned).collect()
}

#[test]
fn after_ctrl_z_and_fg_no_old_row_of_the_live_zone_stays() {
    let fields = fixture();
    let [size, frames, stop, after] = &fields[..] else {
        panic!("4 fields: {fields:?}");
    };
    let (cols, rows) = size.split_once(' ').unwrap();
    let size = Size { cols: cols.parse().unwrap(), rows: rows.parse().unwrap() };
    let mut screen = GhosttyScreen::new(size).expect("libghostty-vt creates a terminal");
    // Grapheme clustering is on, as Ghostty has it by default.
    feed(&mut screen, "\x1b[?2027h$ , why does the build fail\n");
    feed(&mut screen, frames);
    let answer =
        |lines: &[String]| lines.iter().filter(|line| line.contains("The build fails")).count();
    assert_eq!(answer(&lines(&mut screen)), 1);

    // Ctrl+Z: the live zone goes, and the cursor shows again where the live zone
    // started.
    feed(&mut screen, stop);
    assert_eq!(lines(&mut screen), ["$ , why does the build fail"]);
    assert_eq!(screen.snapshot(0).cursor, Cursor { row: 1, col: 0, hidden: false });

    // The shell writes its lines there; after `fg` the live zone stands below them.
    feed(&mut screen, "zsh: suspended (signal)  efr\n$ fg\n");
    feed(&mut screen, after);
    let shown = lines(&mut screen);
    assert_eq!(shown[..3], ["$ , why does the build fail", "zsh: suspended (signal)  efr", "$ fg"]);
    assert_eq!(answer(&shown), 1, "{shown:#?}");
}
