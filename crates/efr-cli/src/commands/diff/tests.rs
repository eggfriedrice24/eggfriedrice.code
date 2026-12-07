use efr_config::DiffGroups;
use efr_protocol::{
    ChangeKind, ClientFrame, ConversationDiff, ConversationDiffResult, ConversationHistoryResult,
    ConversationStatus, ConversationSummary, ConversationsListResult, ErrorBody, ErrorCode, Event,
    EventEnvelope, FileChange, FileChanges, Method, Origin, PageCursor, Seq, TurnId,
};
use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::{counts, shown, sum_turns, summed_kind};
use crate::error::Exit;
use crate::run;
use crate::testing::{
    TestEnv, capture, command, conversation, envelope, now, readable, terminal_facts, turn,
};

const DIFF: &str = "diff --git a/src/main.rs b/src/main.rs\nindex 1111111..2222222 100644\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-\tprintln!(\"old\");\n+\tprintln!(\"a new greeting that is much wider than forty columns\");\n }\ndiff --git a/notes.md b/notes.md\nnew file mode 100644\n--- /dev/null\n+++ b/notes.md\n@@ -0,0 +1 @@\n+# Notes\n";

fn changes() -> FileChanges {
    FileChanges {
        files: vec![
            FileChange {
                path: "src/main.rs".to_owned(),
                kind: ChangeKind::Modified,
                from: None,
                added: 1,
                removed: 1,
                binary: false,
                uncounted: false,
            },
            FileChange {
                path: "notes.md".to_owned(),
                kind: ChangeKind::Added,
                from: None,
                added: 1,
                removed: 0,
                binary: false,
                uncounted: false,
            },
        ],
        more: 0,
        added: 2,
        removed: 1,
    }
}

fn result(diff: Option<&str>) -> ConversationDiffResult {
    ConversationDiffResult { turn_id: turn(), changes: changes(), diff: diff.map(str::to_owned) }
}

fn summary() -> ConversationSummary {
    ConversationSummary {
        id: conversation(),
        title: Some("greet".to_owned()),
        status: ConversationStatus::Idle,
        attention: None,
        created_at: now(),
        updated_at: now(),
        last_seq: Seq::new(9),
        cwd: None,
        scope: None,
        tty: None,
    }
}

#[test]
fn a_diff_on_a_terminal_is_painted_and_ends_with_its_counts() {
    let mut out = Vec::new();
    for cols in [40_u16, 80] {
        for (name, colour) in [("colour", ColourMode::Ansi16), ("NO_COLOR", ColourMode::None)] {
            let options = RenderOptions::new(cols).with_colour(colour);
            let text = shown(&result(Some(DIFF)), false, &DiffGroups::default(), &options);
            out.push(format!("=== {cols} columns, {name}\n{}", readable(&text)));
        }
    }
    insta::assert_snapshot!(out.join("\n"));
}

#[test]
fn in_a_pipe_the_diff_is_the_daemons_text() {
    let options = RenderOptions::new(80).with_terminal(false);
    assert_eq!(shown(&result(Some(DIFF)), false, &DiffGroups::default(), &options), DIFF);
    // A control character cannot reach a terminal behind the pipe; a tab stays.
    let odd = "@@ -1 +1 @@\n-\told\n+new\x1b[2J\n";
    assert_eq!(
        shown(&result(Some(odd)), false, &DiffGroups::default(), &options),
        "@@ -1 +1 @@\n-\told\n+new\u{241b}[2J\n"
    );
}

#[test]
fn a_cut_diff_counts_the_lines_it_left_out() {
    let options = RenderOptions::new(80).with_colour(ColourMode::None);
    let cut = "@@ -1 +1,3 @@\n-old\n+new\n+more\n... 19997 more lines\n";
    let text = readable(&shown(&result(Some(cut)), false, &DiffGroups::default(), &options));
    assert!(text.contains("\u{2026} 19997 more lines"), "{text}");
    assert!(!text.contains("... 19997"), "{text}");
}

#[test]
fn the_stat_lists_the_files() {
    let options = RenderOptions::new(80).with_terminal(false);
    assert_eq!(
        shown(&result(None), true, &DiffGroups::default(), &options),
        "code   +1  -1\ndocs   +1\ntotal  +2  -1\n\n\
         changed  src/main.rs  +1 -1\nnew      notes.md     +1\n2 files changed  +2 -1\n"
    );
    // A turn that changed only code shows no table.
    let mut code = result(None);
    code.changes.files.truncate(1);
    (code.changes.added, code.changes.removed) = (1, 1);
    assert_eq!(
        shown(&code, true, &DiffGroups::default(), &options),
        "changed  src/main.rs  +1 -1\n1 file changed  +1 -1\n"
    );
}

/// Runs `efr <args>` against a daemon that lists the one conversation and answers
/// `conversation.diff` with `answer`; returns the exit, stdout, stderr and the params.
async fn diff_with(
    args: &[&str],
    terminal: bool,
    answer: Result<ConversationDiffResult, ErrorBody>,
    listed: Vec<ConversationSummary>,
) -> (Exit, String, String, Option<ConversationDiff>) {
    let env = TestEnv::new();
    let daemon = env.listen();
    let mut ctx = env.context();
    if terminal {
        ctx.term = terminal_facts();
    }
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let mut asked = None;
        while let Some(frame) = conn.recv().await {
            let ClientFrame::Request { id, method } = frame else { continue };
            match method {
                Method::ConversationsList(_) => {
                    let list = ConversationsListResult {
                        conversations: listed.clone(),
                        next_cursor: None,
                    };
                    conn.reply(id, &list).await;
                }
                Method::ConversationHistory(params) => {
                    // NOTE: two pages, the newest first, so --all must read both.
                    let (events, next_cursor) = match params.cursor {
                        None => (history()[2..].to_vec(), Some(PageCursor::new("older"))),
                        Some(_) => (history()[..2].to_vec(), None),
                    };
                    conn.reply(id, &ConversationHistoryResult { events, next_cursor }).await;
                }
                Method::ConversationDiff(params) => {
                    asked = Some(params);
                    match &answer {
                        Ok(result) => conn.reply(id, result).await,
                        Err(body) => conn.fail(id, body.clone()).await,
                    }
                }
                other => panic!("unexpected {}", other.name()),
            }
        }
        asked
    };
    let mut line = vec!["diff"];
    line.extend_from_slice(args);
    let line = command(&line);
    let (exit, asked) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    (exit, captured.stdout(), captured.stderr(), asked)
}

#[tokio::test]
async fn efr_diff_shows_the_last_turn_of_the_newest_conversation() {
    let (exit, stdout, stderr, asked) =
        Box::pin(diff_with(&[], false, Ok(result(Some(DIFF))), vec![summary()])).await;
    assert_eq!(exit, Exit::Success);
    assert_eq!(
        asked,
        Some(ConversationDiff {
            conversation_id: Some(conversation()),
            turn_id: None,
            stat: false
        })
    );
    assert_eq!(stdout, DIFF);
    assert_eq!(
        stderr,
        "the last turn of the newest conversation; efr diff --turn <id> shows another\n"
    );
}

#[tokio::test]
async fn efr_diff_stat_on_a_terminal_paints_the_counts() {
    let (exit, stdout, _, _) =
        Box::pin(diff_with(&["--stat"], true, Ok(result(None)), vec![summary()])).await;
    assert_eq!(exit, Exit::Success);
    insta::assert_snapshot!(readable(&stdout));
}

#[tokio::test]
async fn efr_diff_turn_asks_for_that_turn_without_a_lookup() {
    let turn = turn().to_string();
    let (exit, _, stderr, asked) =
        Box::pin(diff_with(&["--turn", &turn, "--stat"], false, Ok(result(None)), Vec::new()))
            .await;
    assert_eq!(exit, Exit::Success);
    assert_eq!(
        asked,
        Some(ConversationDiff {
            conversation_id: None,
            turn_id: Some(crate::testing::turn()),
            stat: true
        })
    );
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn a_turn_that_changed_nothing_says_so() {
    let nothing = ConversationDiffResult {
        turn_id: turn(),
        changes: FileChanges::default(),
        diff: Some(String::new()),
    };
    let (exit, stdout, stderr, _) =
        Box::pin(diff_with(&[], false, Ok(nothing), vec![summary()])).await;
    assert_eq!(exit, Exit::Success);
    assert_eq!(stdout, "");
    assert!(stderr.ends_with(&format!("turn {} changed no files\n", turn())), "{stderr}");
}

#[tokio::test]
async fn a_turn_without_a_snapshot_is_an_error_that_says_which_turn() {
    let body = ErrorBody::new(ErrorCode::NotFound, "the conversation has no turn");
    let (exit, stdout, stderr, _) =
        Box::pin(diff_with(&[], false, Err(body), vec![summary()])).await;
    assert_eq!(exit, Exit::DaemonError);
    assert_eq!(stdout, "");
    assert!(
        stderr.ends_with(&format!(
            "efr: there is no diff of the last turn of conversation {}: the conversation has no turn\n",
            conversation()
        )),
        "{stderr}"
    );
}

#[tokio::test]
async fn without_a_conversation_there_is_nothing_to_show() {
    let (exit, stdout, stderr, asked) =
        Box::pin(diff_with(&[], false, Ok(result(None)), Vec::new())).await;
    assert_eq!(exit, Exit::DaemonError);
    assert_eq!(stdout, "");
    assert_eq!(asked, None);
    assert_eq!(stderr, "efr: there is no conversation yet, so no turn changed a file\n");
}

fn turn_id(n: u8) -> TurnId {
    format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02}").parse().unwrap()
}

fn listed(files: Vec<FileChange>, more: u32) -> FileChanges {
    let mut changes = FileChanges::from_files(files);
    changes.more = more;
    changes
}

fn changed(path: &str, kind: ChangeKind, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

fn completed(n: u8, changes: Option<FileChanges>) -> Event {
    Event::TurnCompleted {
        turn_id: turn_id(n),
        usage: None,
        context: None,
        changes,
        stop: None,
        undo: None,
    }
}

fn undo_applied(n: u8, redo: bool) -> Event {
    Event::UndoApplied {
        conversation_id: conversation(),
        undone_turn_id: turn_id(n),
        undo_id: "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap(),
        redo,
        origin: Origin::Cli,
        restored: 1,
        trashed: 0,
        deleted: 0,
        conflicts: 0,
        not_covered: 0,
        refs: Vec::new(),
        trash: None,
        stopped: false,
    }
}

/// The log of a conversation of five turns: one changed no file, one was undone, and
/// one was undone and redone.
fn history() -> Vec<EventEnvelope> {
    let events = vec![
        completed(
            1,
            Some(listed(
                vec![
                    changed("src/a.rs", ChangeKind::Added, 10, 0),
                    changed("tests/a.rs", ChangeKind::Added, 30, 0),
                ],
                0,
            )),
        ),
        completed(2, None),
        completed(3, Some(listed(vec![changed("src/gone.rs", ChangeKind::Added, 99, 0)], 0))),
        undo_applied(3, false),
        completed(
            4,
            Some(listed(
                vec![
                    changed("src/a.rs", ChangeKind::Modified, 4, 2),
                    changed("docs/b.md", ChangeKind::Added, 5, 0),
                ],
                1,
            )),
        ),
        undo_applied(4, false),
        undo_applied(4, true),
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn the_sum_of_the_turns_merges_each_path_and_leaves_out_undone_turns() {
    let events = history();
    let (turns, summed) = sum_turns(events.iter().map(|envelope| &envelope.event));

    assert_eq!(turns, 2);
    assert_eq!(
        summed,
        FileChanges {
            files: vec![
                changed("docs/b.md", ChangeKind::Added, 5, 0),
                // New in turn 1 and changed in turn 4: still new.
                changed("src/a.rs", ChangeKind::Added, 14, 2),
                changed("tests/a.rs", ChangeKind::Added, 30, 0),
            ],
            more: 1,
            added: 49,
            removed: 2,
        }
    );
}

#[test]
fn the_kind_over_several_turns_follows_the_file_from_the_first_to_the_last() {
    use ChangeKind::{Added, Deleted, Modified, Renamed};
    // (first, so far, last) -> summed
    let table = [
        ((Modified, Modified, Modified), Modified),
        ((Added, Added, Modified), Added),
        ((Added, Added, Deleted), Deleted),
        ((Added, Deleted, Added), Added),
        ((Modified, Modified, Deleted), Deleted),
        ((Deleted, Deleted, Added), Modified),
        ((Renamed, Renamed, Modified), Renamed),
        ((Renamed, Renamed, Deleted), Deleted),
        ((Renamed, Deleted, Added), Modified),
        ((Modified, Modified, Added), Modified),
    ];
    for ((first, so_far, last), summed) in table {
        assert_eq!(summed_kind(first, so_far, last), summed, "{first:?} {so_far:?} {last:?}");
    }
}

#[test]
fn the_sum_keeps_the_source_of_a_renamed_file_only_while_it_stays_renamed() {
    let renamed = |n: u8, kind: ChangeKind| {
        let file = FileChange { from: Some("old.rs".to_owned()), ..changed("new.rs", kind, 1, 0) };
        completed(n, Some(listed(vec![file], 0)))
    };
    let events = [renamed(1, ChangeKind::Renamed), renamed(2, ChangeKind::Modified)];
    let (_, summed) = sum_turns(&events);
    assert_eq!(
        (summed.files[0].kind, summed.files[0].from.as_deref()),
        (ChangeKind::Renamed, Some("old.rs"))
    );
    let events = [renamed(1, ChangeKind::Renamed), renamed(2, ChangeKind::Deleted)];
    let (_, summed) = sum_turns(&events);
    assert_eq!(
        (summed.files[0].kind, summed.files[0].from.as_deref()),
        (ChangeKind::Deleted, None)
    );
}

#[tokio::test]
async fn efr_diff_stat_all_adds_up_every_turn_of_the_conversation() {
    let (exit, stdout, stderr, asked) =
        Box::pin(diff_with(&["--stat", "--all"], false, Ok(result(None)), vec![summary()])).await;
    assert_eq!(exit, Exit::Success);
    assert_eq!(asked, None, "no conversation.diff");
    assert_eq!(stderr, "2 turns of the newest conversation that changed files\n");
    // NOTE: the locale of the test is not UTF-8: the glyphs are the ASCII ones.
    assert_eq!(
        stdout,
        "tests  +30\ncode   +14  -2\ndocs    +5\ntotal  +49  -2\n\nnew      docs/b.md   +5\nnew      src/a.rs    +14 -2\nnew      tests/a.rs  \
         +30\n... 1 more file\n4 files changed  +49 -2\n"
    );
}

/// The events of `pages` (the newest page first) as `--all` keeps them, oldest first.
fn kept(pages: &[&[EventEnvelope]]) -> Vec<Event> {
    let filtered: Vec<Vec<Event>> = pages
        .iter()
        .map(|page| page.iter().map(|envelope| envelope.event.clone()).filter(counts).collect())
        .collect();
    filtered.into_iter().rev().flatten().collect()
}

#[test]
fn the_kept_events_of_each_page_add_up_as_the_whole_history() {
    let events = history();
    let whole = sum_turns(events.iter().map(|envelope| &envelope.event));
    for split in 0..=events.len() {
        let (older, newer) = events.split_at(split);
        let kept = kept(&[newer, older]);
        assert_eq!(sum_turns(&kept), whole, "pages split at {split}");
    }
    let kept = kept(&[&events]);
    assert_eq!(kept.len(), 6, "the turn that changed nothing is left out: {kept:#?}");
}

#[test]
fn an_undo_and_a_redo_in_two_pages_keep_their_order() {
    let change = || Some(listed(vec![changed("src/a.rs", ChangeKind::Modified, 1, 0)], 0));
    let log = |events: Vec<Event>| -> Vec<EventEnvelope> {
        events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
    };
    // NOTE: the undo is in the older page and the redo in the newer one: the turn
    // counts. The other way round it does not.
    let redone = log(vec![completed(1, change()), undo_applied(1, false), undo_applied(1, true)]);
    let (older, newer) = redone.split_at(2);
    assert_eq!(sum_turns(&kept(&[newer, older])).0, 1);
    let undone = log(vec![completed(1, change()), undo_applied(1, true), undo_applied(1, false)]);
    let (older, newer) = undone.split_at(2);
    assert_eq!(sum_turns(&kept(&[newer, older])).0, 0);
}

#[tokio::test]
async fn all_reads_pages_of_500_events_and_says_when_it_stops_at_the_page_cap() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let mut limits = Vec::new();
        while let Some(frame) = conn.recv().await {
            let ClientFrame::Request { id, method } = frame else { continue };
            let Method::ConversationHistory(params) = method else {
                panic!("unexpected {}", method.name());
            };
            limits.push(params.limit);
            let n = u8::try_from(limits.len() % 100).unwrap();
            let file = changed(&format!("src/f{n}.rs"), ChangeKind::Modified, 1, 0);
            let events = vec![envelope(1, completed(n, Some(listed(vec![file], 0))))];
            // NOTE: every page names an older one, so only the cap ends the reads.
            let next_cursor = Some(PageCursor::new("older"));
            conn.reply(id, &ConversationHistoryResult { events, next_cursor }).await;
        }
        limits
    };
    let id = conversation().to_string();
    let line = command(&["diff", "--stat", "--all", "--conversation", &id]);
    let (exit, limits) = tokio::join!(run::run(&line, &ctx, &mut out), script);

    assert_eq!(exit, Exit::Success);
    assert_eq!(limits.len(), 1_000, "the page cap");
    assert!(limits.iter().all(|limit| *limit == Some(500)), "{:?}", &limits[..3]);
    assert_eq!(
        captured.stderr(),
        "the history has more than 1000 pages; efr adds up only the turns of the newest 1000\n"
    );
    assert!(captured.stdout().ends_with("100 files changed  +1000\n"), "{}", captured.stdout());
}

#[test]
fn all_needs_stat_and_no_turn() {
    use clap::Parser as _;
    assert!(crate::cli::Cli::try_parse_from(["efr", "diff", "--all"]).is_err());
    let turn = turn().to_string();
    let line = ["efr", "diff", "--stat", "--all", "--turn", turn.as_str()];
    assert!(crate::cli::Cli::try_parse_from(line).is_err());
    assert!(crate::cli::Cli::try_parse_from(["efr", "diff", "--stat", "--all"]).is_ok());
}
