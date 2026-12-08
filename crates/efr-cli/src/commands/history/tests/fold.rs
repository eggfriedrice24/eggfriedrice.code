//! The fold of `format::fold` in a transcript: the calls that changed nothing fold into
//! the rows that the follow view writes for the same turn, which are the rows of the
//! plain frames of the Lanes build. `--verbose` and a pipe fold nothing (D13).

use efr_protocol::{CallProof, ConversationHistoryResult, Event, Seq};
use efr_render::{ColourMode, RenderOptions};
use efr_test_support::design::{Frame, turns};
use jiff::SignedDuration;

use super::{Shown, shown_in, transcript};
use crate::testing::{bare, conversation, envelope, now};

/// A page of `script`, each event at its time after [`now`].
fn page(script: Vec<(i64, Event)>) -> ConversationHistoryResult {
    let mut steers = Vec::new();
    let events = script
        .into_iter()
        .zip(1..)
        .map(|((millis, mut event), seq)| {
            turns::read_steers(&mut event, Seq::new(seq), &mut steers);
            let mut envelope = envelope(seq, event);
            envelope.seq = Seq::new(seq);
            envelope.at = now() + SignedDuration::from_millis(millis);
            envelope
        })
        .collect();
    ConversationHistoryResult { events, next_cursor: None }
}

/// The rows of the transcript of `script` on a terminal of `cols` columns without
/// colour, verbose when `verbose`.
fn rows(script: Vec<(i64, Event)>, cols: u16, verbose: bool) -> Vec<String> {
    let options = RenderOptions::new(cols).with_colour(ColourMode::None);
    let shown = Shown { verbose, ..shown_in(&options) };
    let text = transcript(conversation(), &page(script), &shown);
    text.lines().map(|row| bare(row).trim_end().to_owned()).collect()
}

/// True for a row of folded calls: `✓ N checks`, or a read of the long turn alone.
fn fold_row(row: &str) -> bool {
    let row = row.trim_start();
    row.contains(" checks  ") || row.starts_with("\u{2713} read crates/")
}

/// The rows of folded calls of `rows`.
fn folds(rows: &[String]) -> Vec<String> {
    rows.iter().filter(|row| fold_row(row)).cloned().collect()
}

/// The rows of folded calls of the plain frame `name`.
fn drawn(name: &str) -> Vec<String> {
    let frame = Frame::plain(name).unwrap();
    frame
        .rows
        .iter()
        .map(|row| row.text.trim_end().to_owned())
        .filter(|row| fold_row(row))
        .collect()
}

#[test]
fn a_transcript_folds_the_calls_as_the_frames_draw_them() {
    for cols in [100, 60] {
        let cases =
            [(format!("rex-{cols}"), turns::rex()), (format!("long-{cols}-note"), turns::long())];
        for (name, script) in cases {
            let rows = rows(script, cols, false);
            assert_eq!(folds(&rows), drawn(&name), "{name}: {rows:#?}");
        }
        // NOTE: the frames of imv draw two turns; the first holds the fold.
        let name = format!("imv-{cols}");
        let first = folds(&rows(turns::imv_first(), cols, false));
        assert_eq!(first, drawn(&name), "{name}");
    }
    assert_eq!(folds(&rows(turns::probe(), 100, false)), drawn("fold-cmd-probe"));
}

#[test]
fn a_quiet_probe_alone_is_its_dim_row_in_a_transcript() {
    let script: Vec<(i64, Event)> = turns::probe()
        .into_iter()
        .filter(|(_, event)| match event {
            Event::ToolCallStarted { call_id, .. } | Event::ToolCallCompleted { call_id, .. } => {
                *call_id == turns::call(1)
            }
            _ => true,
        })
        .collect();
    let rows = rows(script, 100, false);
    let want = Frame::plain("probe-alone-cmd").unwrap().rows[0].text.trim_end().to_owned();
    assert!(rows.contains(&want), "{want:?} in {rows:#?}");
}

#[test]
fn verbose_and_snapshots_off_fold_nothing() {
    let verbose = rows(turns::rex(), 100, true);
    assert_eq!(folds(&verbose), Vec::<String>::new(), "{verbose:#?}");
    let off: Vec<(i64, Event)> = turns::rex()
        .into_iter()
        .map(|(millis, mut event)| {
            if let Event::ToolCallCompleted { proof: Some(proof), .. } = &mut event {
                *proof = CallProof::Off;
            }
            (millis, event)
        })
        .collect();
    let rows = rows(off, 100, false);
    assert_eq!(folds(&rows), Vec::<String>::new(), "{rows:#?}");
    let frame = Frame::plain("snapshots-off").unwrap();
    let from = frame.row("\u{2717} find where rex").unwrap();
    let start = rows.iter().position(|row| row.trim_start().starts_with("\u{2717} find")).unwrap();
    for at in 0..5 {
        assert_eq!(rows[start + at], frame.rows[from + at].text.trim_end(), "row {at}");
    }
}
