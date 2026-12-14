use std::cell::Cell;
use std::os::fd::OwnedFd;
use std::sync::atomic::Ordering;

use efr_protocol::ApprovalDecision;
use efr_test_support::Wait;
use pretty_assertions::assert_eq;
use rustix::fs::{Mode, OFlags};
use rustix::pipe::PipeFlags;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{
    InputModes, LocalModes, OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr,
};
use tokio::sync::mpsc;

use super::{
    COUNT_TRIES, ESC_WAIT, Flags, KEY_QUEUE, Key, KeyReader, Read, Typeahead, Woke, after_escape,
    decision, decision_with_always, start_on, typed_so_far, wait,
};

/// A pseudo-terminal pair: the master, which plays the person typing, and the slave,
/// which plays the terminal on stdin.
fn pty() -> (OwnedFd, OwnedFd) {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let slave = rustix::fs::open(
        name.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    (master, slave)
}

fn canonical(fd: &OwnedFd) -> bool {
    tcgetattr(fd).unwrap().local_modes.contains(LocalModes::ICANON)
}

fn echoes(fd: &OwnedFd) -> bool {
    tcgetattr(fd).unwrap().local_modes.contains(LocalModes::ECHO)
}

/// Waits until the key thread has switched the terminal.
fn wait_for_key_mode(probe: &OwnedFd) {
    Wait::new("the key mode").until_blocking(|| !canonical(probe)).unwrap();
}

/// A typed byte as the key thread sends it.
fn byte(key: u8) -> Read {
    Read::Key(Key::Byte(key))
}

#[test]
fn y_allows_n_denies_and_other_keys_mean_nothing() {
    assert_eq!(decision(b'y'), Some(ApprovalDecision::Allow));
    assert_eq!(decision(b'Y'), Some(ApprovalDecision::Allow));
    assert_eq!(decision(b'n'), Some(ApprovalDecision::Deny));
    assert_eq!(decision(b'N'), Some(ApprovalDecision::Deny));
    for key in [b'\r', b'\n', b' ', b'a', 0x1b, 0x03] {
        assert_eq!(decision(key), None, "{key:#x}");
    }
}

#[test]
fn a_gives_always_only_when_the_question_offers_a_rule() {
    for key in *b"aA" {
        assert_eq!(decision_with_always(key, true), Some(ApprovalDecision::AllowAlways));
        assert_eq!(decision_with_always(key, false), None);
    }
    for offered in [true, false] {
        assert_eq!(decision_with_always(b'y', offered), Some(ApprovalDecision::Allow));
        assert_eq!(decision_with_always(b'n', offered), Some(ApprovalDecision::Deny));
        assert_eq!(decision_with_always(b'x', offered), None);
    }
}

#[tokio::test]
async fn a_reader_yields_keys_until_its_source_ends() {
    let (sender, keys) = mpsc::channel(4);
    let mut reader = KeyReader::from_channel(keys);
    sender.send(byte(b'x')).await.unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'x')));
    drop(sender);
    assert_eq!(reader.next().await, None);
    reader.stop().await;
}

#[tokio::test]
async fn the_key_thread_reads_one_key_without_enter_or_echo_and_restores_the_terminal() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    assert!(canonical(&probe) && echoes(&probe));

    let mut reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    assert!(!echoes(&probe));
    let signals = tcgetattr(&probe).unwrap().local_modes.contains(LocalModes::ISIG);
    assert!(signals, "Ctrl+C still sends SIGINT, which interrupts the turn");
    rustix::io::write(&master, b"y").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'y')));

    reader.stop().await;
    assert!(canonical(&probe), "the line mode is back");
    assert!(echoes(&probe), "echo is back");
}

#[tokio::test]
async fn keys_typed_before_the_question_are_discarded() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    rustix::io::write(&master, b"y").unwrap();

    let mut reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    rustix::io::write(&master, b"n").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'n')));
    reader.stop().await;
}

#[tokio::test]
async fn a_descriptor_that_is_not_a_terminal_ends_the_keys_at_once() {
    let (read, write) = std::io::pipe().unwrap();
    drop(write);
    let mut reader = start_on(OwnedFd::from(read), Typeahead::Discard).unwrap();
    assert_eq!(reader.next().await, None);
    reader.stop().await;
}

#[tokio::test]
async fn stopping_a_reader_whose_queue_is_full_ends_and_restores_the_terminal() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    // A paste longer than the queue, which nobody reads: the thread ends up blocked
    // on a full queue.
    rustix::io::write(&master, &[b'x'; 2 * KEY_QUEUE]).unwrap();
    full_queue(&reader).await;

    reader.stop().await;
    assert!(canonical(&probe), "the line mode is back");
    assert!(echoes(&probe), "echo is back");
}

/// What a line read from the terminal on `probe` after `master` ends it with Enter.
fn next_line(master: &OwnedFd, probe: &OwnedFd) -> Vec<u8> {
    rustix::io::write(master, b"\n").unwrap();
    let mut line = [0_u8; 128];
    let read = rustix::io::read(probe, &mut line).unwrap();
    line[..read].to_vec()
}

/// A reader whose thread is blocked on a full queue, with keys still unread behind it.
/// Every key typed is either taken by the thread or waits in the terminal.
async fn full_reader(master: &OwnedFd, slave: OwnedFd, probe: &OwnedFd) -> KeyReader {
    let reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(probe);
    rustix::io::write(master, &[b'x'; 2 * KEY_QUEUE]).unwrap();
    full_queue(&reader).await;
    // NOTE: a full queue is not enough for a mark. The thread may hold the next byte in
    // a read that did not count it yet, and the pseudo-terminal passes the written bytes
    // to the input queue of its other end later, on a kernel worker; a mark counts
    // neither. Under load, the test of the mark saw a key typed before it as typed
    // after it.
    Wait::new("every key taken or waiting in the terminal")
        .until_blocking(|| {
            let taken = reader.flags.taken.load(Ordering::Acquire);
            taken + rustix::io::ioctl_fionread(probe).unwrap() == 2 * KEY_QUEUE as u64
        })
        .unwrap();
    reader
}

/// Waits until the key thread has filled the queue of `reader`.
async fn full_queue(reader: &KeyReader) {
    Wait::new("a full key queue").until(|| reader.keys.len() >= KEY_QUEUE).await.unwrap();
}

#[tokio::test]
async fn stopping_while_discarding_throws_away_the_unread_input() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let reader = full_reader(&master, slave, &probe).await;

    reader.stop_discarding().await;
    assert!(canonical(&probe) && echoes(&probe));
    assert_eq!(next_line(&master, &probe), b"\n", "nothing typed before is left");
}

#[tokio::test]
async fn a_plain_stop_leaves_the_unread_input_for_the_next_reader() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let reader = full_reader(&master, slave, &probe).await;

    reader.stop().await;
    let line = next_line(&master, &probe);
    assert!(line.len() > 1 && line.starts_with(b"x"), "{line:?}");
}

#[tokio::test]
async fn a_stop_for_the_row_keeps_every_key_that_the_thread_read() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    let typed: Vec<u8> = (b'a'..=b'z').chain(b'A'..=b'Z').take(2 * KEY_QUEUE).collect();
    rustix::io::write(&master, &typed).unwrap();
    // The thread holds one more key than the queue, blocked on its send.
    full_queue(&reader).await;
    // NOTE: a full queue is not enough: the thread may not have read that key yet, and
    // a stop that it sees before the read takes no byte more.
    Wait::new("the key after a full queue taken")
        .until_blocking(|| reader.flags.taken.load(Ordering::Acquire) == KEY_QUEUE as u64 + 1)
        .unwrap();

    let kept = reader.stop_keeping().await;
    assert!(canonical(&probe) && echoes(&probe), "the terminal is restored");
    let kept: Vec<u8> = kept.into_iter().map(Key::byte).collect();
    assert_eq!(kept, typed[..=KEY_QUEUE], "the queue and the key that the thread held");
    let rest = next_line(&master, &probe);
    assert!(rest.starts_with(&typed[kept.len()..]), "the rest is for the shell: {rest:?}");
}

#[tokio::test]
async fn a_stop_for_the_row_of_a_reader_without_a_thread_keeps_its_queue() {
    let (sender, keys) = mpsc::channel(4);
    let reader = KeyReader::from_channel(keys);
    sender.send(byte(b'a')).await.unwrap();
    sender.send(Read::Key(Key::Esc)).await.unwrap();
    assert_eq!(reader.stop_keeping().await, [Key::Byte(b'a'), Key::Esc]);
}

#[tokio::test]
async fn discarding_the_queue_drops_only_the_keys_that_wait_in_it() {
    let (sender, keys) = mpsc::channel(4);
    let mut reader = KeyReader::from_channel(keys);
    sender.send(byte(b'a')).await.unwrap();
    sender.send(byte(b'b')).await.unwrap();
    reader.discard_queued();
    sender.send(byte(b'c')).await.unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'c')));
    reader.stop().await;
}

#[tokio::test]
async fn the_rows_reader_keeps_the_keys_typed_before_it_started() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    rustix::io::write(&master, b"ab").unwrap();

    let mut reader = start_on(slave, Typeahead::Keep).unwrap();
    wait_for_key_mode(&probe);
    assert_eq!(reader.next().await, Some(Key::Byte(b'a')));
    assert_eq!(reader.next().await, Some(Key::Byte(b'b')));
    reader.stop().await;
}

#[tokio::test]
async fn enter_and_ctrl_j_stay_two_keys() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let mut reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    rustix::io::write(&master, b"\r\n").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'\r')));
    assert_eq!(reader.next().await, Some(Key::Byte(b'\n')));
    reader.stop().await;
    let restored = tcgetattr(&probe).unwrap().input_modes.contains(InputModes::ICRNL);
    assert!(restored, "the map of carriage return to newline is back");
}

#[tokio::test]
async fn an_escape_byte_alone_is_the_esc_key_and_a_sequence_stays_bytes() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let mut reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    rustix::io::write(&master, b"\x1b").unwrap();
    assert_eq!(reader.next().await, Some(Key::Esc));
    // An arrow key: the terminal writes its bytes in one go.
    rustix::io::write(&master, b"\x1b[A").unwrap();
    let mut keys = Vec::new();
    for _ in 0..3 {
        keys.push(reader.next().await.unwrap());
    }
    assert_eq!(keys, [Key::Byte(0x1b), Key::Byte(b'['), Key::Byte(b'A')]);
    assert_eq!(Key::Esc.byte(), 0x1b, "a line that reads bytes sees the escape byte");
    reader.stop().await;
}

/// Waits until the thread confirmed the flush of `reader`, and checks that every key
/// that came before the confirmation was thrown away.
///
/// An empty terminal does not tell that the thread flushed: it may have read every
/// byte before it saw the flush. A key typed then can come back from the read that
/// was running when the flush came, before [`Read::Flushed`], and the flush throws it
/// away too. The tests that typed a key once the terminal was empty waited forever for
/// it under load.
async fn flushed(reader: &mut KeyReader) {
    while reader.flushing {
        let read = reader.keys.recv().await.expect("the thread confirms the flush");
        assert_eq!(reader.take(read), None, "a key before the confirmation is thrown away");
    }
}

#[tokio::test]
async fn a_flush_throws_away_what_was_typed_and_reads_on() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let mut reader = full_reader(&master, slave, &probe).await;

    reader.flush();
    flushed(&mut reader).await;
    assert_eq!(rustix::io::ioctl_fionread(&probe).unwrap(), 0, "the thread threw away the rest");
    rustix::io::write(&master, b"y").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'y')), "only the key after the flush");
    assert!(!canonical(&probe) && !echoes(&probe), "the mode stays");
    reader.stop().await;
}

/// A mark keeps what was typed: the keys that wait in the queue and in the terminal
/// come first and count as typed before it, and only the keys after it do not.
#[tokio::test]
async fn a_mark_keeps_what_was_typed_and_tells_it_from_what_comes_after() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let mut reader = full_reader(&master, slave, &probe).await;

    reader.mark();
    rustix::io::write(&master, b"y").unwrap();
    for _ in 0..2 * KEY_QUEUE {
        assert_eq!(reader.next().await, Some(Key::Byte(b'x')), "every key typed before");
        assert!(reader.before_mark());
    }
    assert_eq!(reader.next().await, Some(Key::Byte(b'y')));
    assert!(!reader.before_mark(), "typed after the mark");
    reader.stop().await;
}

/// The review finding: the thread saw a mark only after its read returned, so a key
/// typed just after the mark, which that read returned, counted as typed before it and
/// went to the input row, also the first letters of a password. The count is taken at
/// the mark now.
#[tokio::test]
async fn a_key_that_a_read_returns_after_the_mark_counts_as_typed_after_it() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let mut reader = start_on(slave, Typeahead::Keep).unwrap();
    wait_for_key_mode(&probe);
    rustix::io::write(&master, b"a").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'a')));

    reader.mark();
    rustix::io::write(&master, b"h").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'h')));
    assert!(!reader.before_mark(), "typed after the mark");
    reader.stop().await;
}

/// A key that a flush threw away never comes, so the keys after the flush count as
/// typed after the mark.
#[tokio::test]
async fn after_a_flush_no_key_counts_as_typed_before_the_mark() {
    let (master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let mut reader = full_reader(&master, slave, &probe).await;

    reader.flush();
    reader.mark();
    flushed(&mut reader).await;
    rustix::io::write(&master, b"y").unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'y')), "only the key after the flush");
    assert!(!reader.before_mark(), "typed after the mark");
    reader.stop().await;
}

/// A reader without a thread marks nothing, unless its test confirms the mark.
#[tokio::test]
async fn a_mark_of_a_reader_without_a_thread_waits_for_its_confirmation() {
    let (sender, keys) = mpsc::channel(4);
    let mut plain = KeyReader::from_channel(keys);
    plain.mark();
    sender.send(byte(b'a')).await.unwrap();
    assert_eq!(plain.next().await, Some(Key::Byte(b'a')));
    assert!(!plain.before_mark());
    plain.stop().await;

    let (sender, keys) = mpsc::channel(4);
    let mut confirming = KeyReader::from_channel_confirming(keys);
    confirming.mark();
    sender.send(byte(b'a')).await.unwrap();
    sender.send(Read::Marked).await.unwrap();
    sender.send(byte(b'b')).await.unwrap();
    assert_eq!(confirming.next().await, Some(Key::Byte(b'a')));
    assert!(confirming.before_mark());
    assert_eq!(confirming.next().await, Some(Key::Byte(b'b')));
    assert!(!confirming.before_mark());
    confirming.stop().await;
}

#[tokio::test]
async fn a_flush_of_a_reader_without_a_thread_drops_its_queue() {
    let (sender, keys) = mpsc::channel(4);
    let mut reader = KeyReader::from_channel(keys);
    sender.send(byte(b'a')).await.unwrap();
    reader.flush();
    sender.send(byte(b'b')).await.unwrap();
    assert_eq!(reader.next().await, Some(Key::Byte(b'b')));
    reader.stop().await;
}

#[tokio::test]
async fn a_stop_gives_the_terminal_its_settings_back_and_the_return_sets_the_mode_again() {
    let (_master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let before = tcgetattr(&probe).unwrap();
    let reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    // Ctrl+Z: the shell gets the settings from before the key mode, at once.
    reader.suspend();
    let given = tcgetattr(&probe).unwrap();
    assert_eq!(given.local_modes, before.local_modes);
    assert_eq!(given.input_modes, before.input_modes);
    assert!(echoes(&probe) && canonical(&probe));

    // `fg`: the thread sets the key mode again.
    reader.resumed();
    wait_for_key_mode(&probe);
    assert!(!echoes(&probe));
    reader.stop().await;
}

/// The key thread and the terminal while a mark counts: the thread took `taken` keys and
/// `waiting` bytes wait in the terminal.
struct Typing {
    taken: Cell<u64>,
    waiting: Cell<u64>,
}

impl Typing {
    fn new(taken: u64, waiting: u64) -> Typing {
        Typing { taken: Cell::new(taken), waiting: Cell::new(waiting) }
    }

    /// The thread reads one key from the terminal and counts it.
    fn read(&self) {
        if self.waiting.get() > 0 {
            self.waiting.set(self.waiting.get() - 1);
            self.taken.set(self.taken.get() + 1);
        }
    }

    fn typed(&self) -> u64 {
        self.taken.get() + self.waiting.get()
    }
}

/// The stress finding: the mark counted the terminal first, and a key that the thread
/// read before the count of the keys it took was in both. The first key typed after
/// the mark then counted as typed before it and went to the row, also the first letter
/// of a password.
#[test]
fn a_key_that_the_thread_reads_after_the_terminal_count_counts_once() {
    let typing = Typing::new(16, 16);
    let first = Cell::new(true);
    let typed = typed_so_far(
        || typing.taken.get(),
        || {
            let waiting = typing.waiting.get();
            if first.replace(false) {
                typing.read();
            }
            Some(waiting)
        },
    );
    assert_eq!(typed, Some(typing.typed()));
}

#[test]
fn a_key_that_the_thread_reads_between_the_counts_is_counted() {
    let typing = Typing::new(16, 16);
    let first = Cell::new(true);
    let typed = typed_so_far(
        || {
            let taken = typing.taken.get();
            if first.replace(false) {
                typing.read();
            }
            taken
        },
        || Some(typing.waiting.get()),
    );
    assert_eq!(typed, Some(typing.typed()));
}

/// A thread that reads a paste during every count: the count stops after a few tries
/// and is short, never too high.
#[test]
fn a_count_during_a_paste_stops_and_is_never_too_high() {
    let typing = Typing::new(0, 100);
    let counts = Cell::new(0);
    let typed = typed_so_far(
        || typing.taken.get(),
        || {
            counts.set(counts.get() + 1);
            let waiting = typing.waiting.get();
            typing.read();
            Some(waiting)
        },
    )
    .unwrap();
    assert_eq!(counts.get(), COUNT_TRIES);
    assert!(typed <= typing.typed(), "{typed} of {}", typing.typed());
}

#[test]
fn a_terminal_that_cannot_count_gives_no_count() {
    assert_eq!(typed_so_far(|| 3, || None), None);
}

/// The modes of a terminal that reads single keys: what the key thread sets, for the
/// tests that call its parts on the thread of the test.
fn key_mode(fd: &OwnedFd) {
    let mut keyed = tcgetattr(fd).unwrap();
    keyed.local_modes.remove(LocalModes::ICANON | LocalModes::ECHO);
    keyed.special_codes[SpecialCodeIndex::VMIN] = 0;
    keyed.special_codes[SpecialCodeIndex::VTIME] = 0;
    tcsetattr(fd, OptionalActions::Now, &keyed).unwrap();
}

/// A wake pipe as the key thread has it: the read end and the write end.
fn wake_pipe() -> (OwnedFd, OwnedFd) {
    rustix::pipe::pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).unwrap()
}

/// Writes `bytes` as typed and waits until they wait in the terminal `slave`.
fn typed(master: &OwnedFd, slave: &OwnedFd, bytes: &[u8]) {
    rustix::io::write(master, bytes).unwrap();
    Wait::new("the typed bytes in the terminal")
        .until_blocking(|| rustix::io::ioctl_fionread(slave).unwrap() == bytes.len() as u64)
        .unwrap();
}

/// The finding of the streaming plan (slice 1): a read waited up to a tenth of a second
/// (`VTIME` 1), and the stop at the end of a turn waited for it, so the last frame and
/// the shell's prompt came 0 to 104 ms late. The thread now waits in `poll`, and a read
/// never waits.
#[tokio::test]
async fn in_the_key_mode_a_read_never_waits_and_the_stop_restores_the_old_times() {
    let (_master, slave) = pty();
    let probe = rustix::io::dup(&slave).unwrap();
    let before = tcgetattr(&probe).unwrap().special_codes;
    let reader = start_on(slave, Typeahead::Discard).unwrap();
    wait_for_key_mode(&probe);
    let keyed = tcgetattr(&probe).unwrap().special_codes;
    assert_eq!(keyed[SpecialCodeIndex::VMIN], 0);
    assert_eq!(keyed[SpecialCodeIndex::VTIME], 0, "a read never holds a stop");

    reader.stop_keeping().await;
    let after = tcgetattr(&probe).unwrap().special_codes;
    assert_eq!(after[SpecialCodeIndex::VMIN], before[SpecialCodeIndex::VMIN]);
    assert_eq!(after[SpecialCodeIndex::VTIME], before[SpecialCodeIndex::VTIME]);
}

/// A wake comes before a key that waits: the flags can stop the thread before it reads.
#[test]
fn a_wake_goes_before_a_key_that_waits() {
    let (master, slave) = pty();
    key_mode(&slave);
    let (woken, wake) = wake_pipe();
    typed(&master, &slave, b"x");
    rustix::io::write(&wake, &[1, 1]).unwrap();
    assert_eq!(wait(&slave, &woken, None).unwrap(), Woke::Flags);
    assert_eq!(wait(&slave, &woken, None).unwrap(), Woke::Terminal { hangup: false });
    drop(wake);
    assert_eq!(wait(&slave, &woken, None).unwrap(), Woke::Gone, "the consumer is gone");
}

/// A stop while the thread waits for the byte after an escape byte ends the wait at once
/// and reads nothing more: the byte stays for the shell.
#[test]
fn a_stop_ends_the_wait_after_an_escape_byte_and_takes_no_byte() {
    let (master, slave) = pty();
    key_mode(&slave);
    let (woken, wake) = wake_pipe();
    typed(&master, &slave, b"[");
    let flags = Flags::default();
    flags.stop.store(true, Ordering::Release);
    rustix::io::write(&wake, &[1]).unwrap();
    assert_eq!(after_escape(&slave, &woken, &flags).unwrap(), None, "the Esc key");
    assert_eq!(rustix::io::ioctl_fionread(&slave).unwrap(), 1, "the byte stays");
}

/// A flush, a mark or a resume ends the wait after an escape byte with the byte that came
/// already: the rest of a sequence comes in the same write.
#[test]
fn a_wake_ends_the_wait_after_an_escape_byte_with_the_byte_that_came() {
    let (master, slave) = pty();
    key_mode(&slave);
    let (woken, wake) = wake_pipe();
    let flags = Flags::default();
    rustix::io::write(&wake, &[1]).unwrap();
    assert_eq!(after_escape(&slave, &woken, &flags).unwrap(), None, "nothing came");
    typed(&master, &slave, b"[");
    rustix::io::write(&wake, &[1]).unwrap();
    assert_eq!(after_escape(&slave, &woken, &flags).unwrap(), Some(b'['));
}

/// An escape byte that nothing follows is the Esc key after the escape wait.
#[test]
fn an_escape_byte_alone_waits_the_escape_time() {
    let (_master, slave) = pty();
    key_mode(&slave);
    let (woken, _wake) = wake_pipe();
    let started = std::time::Instant::now();
    assert_eq!(after_escape(&slave, &woken, &Flags::default()).unwrap(), None);
    let waited = started.elapsed();
    let limit = std::time::Duration::from_nanos(ESC_WAIT.tv_nsec.unsigned_abs());
    assert!(waited >= limit / 2, "{waited:?}");
}
