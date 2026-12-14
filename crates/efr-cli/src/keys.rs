//! Keys from the terminal: one-key answers to approval requests, the bytes of an
//! answer line for a command that waits for input (`crate::answer` edits the line), and
//! the keys of the input row of a turn (`crate::row` edits that one).
//!
//! While keys are read, a named thread puts the terminal on stdin into non-canonical
//! mode without echo, so a single key arrives without Enter and does not show: a
//! password typed for a command never appears, and the CLI echoes a visible answer
//! itself. Signals stay on, so Ctrl+C still interrupts the turn. The thread waits in
//! `poll` on the terminal and on a wake pipe, and a read never waits (`VMIN` 0, `VTIME`
//! 0). A stop, a flush, a mark that the thread confirms and a resume write a byte into
//! the pipe, so the thread acts on them at once, without a signal and without a read
//! timeout. It restores the terminal's settings itself, and only then reports that it
//! is done. Nothing therefore exits while the terminal is still in that mode, and no
//! read is left behind to swallow a line the user types into the shell later. Once the
//! thread sees the stop, it reads no byte more: what the user types after it stays for
//! the shell.
//!
//! Keys typed before the question appeared are discarded first: a stray key from
//! earlier never answers it, and text typed earlier, such as a password typed blind
//! while a command waited, is not left for the shell to read after `efr` exits. A
//! reader that read an answer line also discards what is still unread when it stops,
//! before echo comes back, so the rest of a password never shows or reaches the shell.
//!
//! The input row of a turn reads keys for the whole turn ([`Keys::keep`]): its reader
//! keeps the typeahead, because the user typed it for the row before the row showed.
//! The terminal's map of carriage return to newline (`ICRNL`) is off, so Enter (a
//! carriage return) and Ctrl+J (a newline) stay two keys. An escape byte that no other
//! byte follows within [`ESC_WAIT`] is a press of Esc ([`Key::Esc`]): a terminal sends
//! the bytes of an escape sequence in one write, so they come together.
//! [`KeyReader::flush`] throws away what was typed so far without leaving the mode, for
//! the moment a password line gives the keys back to the row. [`KeyReader::mark`] keeps
//! it instead, and tells the keys typed before a question appeared, which can go to the
//! row, from the keys typed after it, which answer the question. It counts at once, on
//! the caller's thread, the keys that the thread took from the terminal and the bytes
//! that still wait in the terminal (`FIONREAD`): the keys up to that count come before
//! the mark. The thread may be inside a read when the mark comes, so it cannot tell
//! itself whether a byte that the read returns came before the mark. Without a count,
//! the thread reads every byte that waits in the terminal when it sees the mark, sends
//! it, and then sends [`Read::Marked`].

use std::fmt;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use efr_protocol::ApprovalDecision;
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::io::Errno;
use rustix::pipe::PipeFlags;
use rustix::termios::{
    InputModes, LocalModes, OptionalActions, QueueSelector, SpecialCodeIndex, Termios, tcflush,
    tcgetattr, tcsetattr,
};
use tokio::sync::{mpsc, oneshot};

use crate::error::CliError;

/// The stack of the key thread; its loop is one read deep.
const THREAD_STACK: usize = 64 * 1024;

/// Keys waiting for the consumer; a person types far slower than this drains.
const KEY_QUEUE: usize = 16;

/// The escape byte, which starts an escape sequence or is the Esc key alone.
pub(crate) const ESC: u8 = 0x1b;

/// How long the thread waits for the byte after an escape byte: an escape byte that no
/// other byte follows in this time is the Esc key. It is the read timeout that the
/// thread used before it waited in `poll` (`VTIME` 1).
const ESC_WAIT: Timespec = Timespec { tv_sec: 0, tv_nsec: 100_000_000 };

/// The answer a key gives, if any: `y` allows, `n` denies, anything else is ignored.
pub(crate) fn decision(key: u8) -> Option<ApprovalDecision> {
    match key {
        b'y' | b'Y' => Some(ApprovalDecision::Allow),
        b'n' | b'N' => Some(ApprovalDecision::Deny),
        _ => None,
    }
}

/// The answer a key gives to an exit question: `y` allows and `n` denies, as
/// [`decision`] says, and `a` gives [`ApprovalDecision::AllowAlways`] when the question
/// offers a rule (`offered`). An `a` never answers at once: the caller asks for the
/// confirm first. Anything else is ignored.
pub(crate) fn decision_with_always(key: u8, offered: bool) -> Option<ApprovalDecision> {
    match key {
        b'a' | b'A' if offered => Some(ApprovalDecision::AllowAlways),
        _ => decision(key),
    }
}

/// One key from the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// One byte of what was typed: a character, a part of one, or a part of an escape
    /// sequence.
    Byte(u8),
    /// The Esc key alone: an escape byte that no other byte followed within
    /// [`ESC_WAIT`].
    Esc,
}

impl Key {
    /// The byte of the key. Esc is the escape byte, as a line that reads bytes sees it.
    pub(crate) fn byte(self) -> u8 {
        match self {
            Key::Byte(byte) => byte,
            Key::Esc => ESC,
        }
    }
}

/// What the key thread sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// A key.
    Key(Key),
    /// The thread threw away the unread input, as [`KeyReader::flush`] asked: every
    /// key before this one goes too. They are the keys typed before the flush, and the
    /// key that the read which ran at the flush returned, which can be a key typed just
    /// after it.
    Flushed,
    /// The thread sent every byte that waited in the terminal when
    /// [`KeyReader::mark`] asked: every key before this one was typed before the mark.
    Marked,
}

/// Where keys come from.
pub(crate) trait Keys: Send + Sync + fmt::Debug {
    /// True when there is a terminal to read keys from.
    fn available(&self) -> bool;

    /// Starts reading single keys, after it throws away the keys typed before.
    fn start(&self) -> Result<KeyReader, CliError>;

    /// Starts reading single keys and keeps the keys typed before: the input row reads
    /// what the user typed while `efr` started.
    fn keep(&self) -> Result<KeyReader, CliError>;
}

/// The flags that the consumer sets and the key thread reads.
#[derive(Debug, Default)]
struct Flags {
    stop: AtomicBool,
    /// Set before `stop`: input that is still unread goes when the terminal is restored.
    discard: AtomicBool,
    /// Throw away the unread input now, and send [`Read::Flushed`].
    flush: AtomicBool,
    /// Send the unread input now, and then [`Read::Marked`].
    mark: AtomicBool,
    /// Set the key mode again: a stop (Ctrl+Z) gave the terminal to the shell, which
    /// may have changed it.
    reapply: AtomicBool,
    /// The terminal's settings from before the key mode, which a stop puts back for the
    /// shell; set once the thread has read them.
    saved: OnceLock<Termios>,
    /// How many keys the thread took from the terminal so far. It counts a key as soon
    /// as its byte is read, before it sends the key.
    taken: AtomicU64,
}

/// Keys as they are typed, until [`stop`](KeyReader::stop).
#[derive(Debug)]
pub(crate) struct KeyReader {
    keys: mpsc::Receiver<Read>,
    flags: Arc<Flags>,
    /// A thread reads the keys and owns the other end of the queue; the reader of a
    /// test's channel has none.
    threaded: bool,
    /// The source confirms a flush with [`Read::Flushed`] and a mark with
    /// [`Read::Marked`]: the thread does, and a test's channel may.
    confirms: bool,
    /// A flush was asked for and the thread did not confirm it yet: the keys until then
    /// are thrown away.
    flushing: bool,
    /// A mark was asked for and the thread did not confirm it yet: the keys until then
    /// were typed before the mark.
    marking: bool,
    /// A descriptor of the terminal, to count the bytes that wait in it at a mark and
    /// to give the terminal its settings back at a stop; `None` for a test's channel.
    tty: Option<OwnedFd>,
    /// How many keys came from the queue so far, also those that a flush threw away.
    received: u64,
    /// The keys numbered below this one were typed before the last counted mark.
    mark_end: u64,
    /// The key that came last was typed before the last mark.
    last_before: bool,
    /// The write end of the thread's wake pipe: a byte in it makes the thread look at
    /// its flags at once, and its close makes the thread end. `None` without a thread.
    wake: Option<OwnedFd>,
    done: oneshot::Receiver<()>,
}

impl KeyReader {
    /// A reader over `keys` whose source sets nothing up, for tests.
    #[cfg(test)]
    pub(crate) fn from_channel(keys: mpsc::Receiver<Read>) -> KeyReader {
        let (finished, done) = oneshot::channel();
        drop(finished);
        KeyReader {
            keys,
            flags: Arc::default(),
            threaded: false,
            confirms: false,
            flushing: false,
            marking: false,
            tty: None,
            received: 0,
            mark_end: 0,
            last_before: false,
            wake: None,
            done,
        }
    }

    /// A reader over `keys` that acts as one with a thread: the test sends
    /// [`Read::Flushed`] and [`Read::Marked`] where the thread would.
    #[cfg(test)]
    pub(crate) fn from_channel_confirming(keys: mpsc::Receiver<Read>) -> KeyReader {
        KeyReader { confirms: true, ..KeyReader::from_channel(keys) }
    }

    /// A reader over `keys` that stops as one with a thread does: a stop ends only once
    /// the test drops the sender of `keys` and the sender of `done`, as the thread does
    /// when it restored the terminal. The test holds the stop so.
    #[cfg(test)]
    pub(crate) fn held(keys: mpsc::Receiver<Read>, done: oneshot::Receiver<()>) -> KeyReader {
        let mut reader = KeyReader::from_channel_confirming(keys);
        reader.threaded = true;
        reader.done = done;
        reader
    }

    /// Whether the reader was asked to stop, for tests.
    #[cfg(test)]
    pub(crate) fn stop_flag(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let flags = Arc::clone(&self.flags);
        Arc::new(move || flags.stop.load(Ordering::Acquire))
    }

    /// Wakes the thread, so that it looks at its flags at once. A full pipe wakes it
    /// already, and a thread that is gone needs no wake.
    fn wake(&self) {
        if let Some(wake) = &self.wake
            && let Err(errno) = rustix::io::write(wake, &[1])
            && errno != Errno::AGAIN
        {
            tracing::debug!(%errno, "the key thread could not be woken");
        }
    }

    /// Whether the reader was stopped with its unread input thrown away, for tests.
    #[cfg(test)]
    pub(crate) fn discard_flag(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let flags = Arc::clone(&self.flags);
        Arc::new(move || flags.discard.load(Ordering::Acquire))
    }

    /// The next key; `None` once the source has ended. [`before_mark`](Self::before_mark)
    /// then says whether it was typed before the last mark.
    pub(crate) async fn next(&mut self) -> Option<Key> {
        loop {
            let read = self.keys.recv().await?;
            if let Some(key) = self.take(read) {
                return Some(key);
            }
        }
    }

    /// What `read` from the queue gives: a key, unless a flush throws it away. It
    /// counts the key and notes whether it came before the last mark.
    fn take(&mut self, read: Read) -> Option<Key> {
        match read {
            Read::Flushed => {
                self.flushing = false;
                // NOTE: a key that the flush threw away never comes, so the count of a
                // mark may be too high now; the keys after the flush count as typed
                // after the mark, so they never land in the row by mistake.
                self.mark_end = self.mark_end.min(self.received);
                None
            }
            Read::Marked => {
                self.marking = false;
                None
            }
            Read::Key(key) => {
                let index = self.received;
                self.received = self.received.saturating_add(1);
                if self.flushing {
                    return None;
                }
                self.last_before = self.marking || index < self.mark_end;
                Some(key)
            }
        }
    }

    /// True while the keys come from before the last [`mark`](Self::mark): the key that
    /// [`next`](Self::next) or [`queued`](Self::queued) gave last was typed before it.
    pub(crate) fn before_mark(&self) -> bool {
        self.last_before
    }

    /// Marks the keys typed so far, also those that the thread did not read yet: they
    /// come first, and [`before_mark`](Self::before_mark) is true for them. The keys
    /// typed after the mark answer a question that appears now. The count is taken
    /// now, so a key that the thread reads a moment later is never counted before the
    /// mark.
    ///
    /// A byte that the terminal did not put into its input queue yet, or that a read of
    /// the thread holds and did not count yet, counts as typed after the mark: the count
    /// can be short, but it is never too high, so a key typed after the mark never
    /// counts as typed before it.
    pub(crate) fn mark(&mut self) {
        let typed = self.tty.as_ref().and_then(|tty| {
            typed_so_far(
                || self.flags.taken.load(Ordering::Acquire),
                || rustix::io::ioctl_fionread(tty).ok(),
            )
        });
        match typed {
            Some(typed) => self.mark_end = typed,
            None if self.confirms => {
                self.flags.mark.store(true, Ordering::Release);
                self.marking = true;
                self.wake();
            }
            None => {}
        }
    }

    /// Drops the keys that wait in the queue, so that a new question is answered only
    /// by keys typed after it appeared, as a new reader's flush would do.
    pub(crate) fn discard_queued(&mut self) {
        while self.queued().is_some() {}
    }

    /// The next key that already waits in the queue, without waiting for one.
    pub(crate) fn queued(&mut self) -> Option<Key> {
        loop {
            let read = self.keys.try_recv().ok()?;
            if let Some(key) = self.take(read) {
                return Some(key);
            }
        }
    }

    /// Throws away every key typed so far, also the keys that the thread did not read
    /// yet, and goes on reading in the same mode: the rest of a password typed for a
    /// command must not reach the input row.
    ///
    /// The wake makes the thread do the flush at once, and the keys until its
    /// [`Read::Flushed`] go. A key that the thread read just before it woke cannot be
    /// told from a key typed before the flush, so a key typed in that moment goes too.
    /// A lost key is safer than a part of a password in the row.
    pub(crate) fn flush(&mut self) {
        self.discard_queued();
        if self.confirms {
            self.flags.flush.store(true, Ordering::Release);
            self.flushing = true;
            self.wake();
        }
    }

    /// The process stops (Ctrl+Z): the terminal gets back the settings that it had
    /// before the key mode, on the caller's thread and at once, so the shell finds them
    /// as it left them. [`resumed`](Self::resumed) sets the key mode again.
    pub(crate) fn suspend(&self) {
        if let (Some(tty), Some(saved)) = (&self.tty, self.flags.saved.get())
            && let Err(errno) = tcsetattr(tty, OptionalActions::Now, saved)
        {
            tracing::debug!(%errno, "the terminal's settings could not be restored for a stop");
        }
    }

    /// The process runs again after a stop: the thread sets its mode again, in case
    /// the shell changed the terminal meanwhile.
    pub(crate) fn resumed(&self) {
        self.flags.reapply.store(true, Ordering::Release);
        self.wake();
    }

    /// Stops reading and waits until the terminal's settings are restored; keys that
    /// were typed and not read yet stay for whatever reads the terminal next.
    pub(crate) async fn stop(self) {
        self.finish().await;
    }

    /// Stops reading like [`stop`](Self::stop), and returns every key that the reader
    /// read until it stopped, also the keys that it read after the stop was asked for.
    /// The input row takes them, so a key typed as the turn ends is never lost; the keys
    /// typed after the thread stopped stay for the shell.
    pub(crate) async fn stop_keeping(mut self) -> Vec<Key> {
        let mut kept = Vec::new();
        if !self.threaded {
            while let Some(key) = self.queued() {
                kept.push(key);
            }
            self.finish().await;
            return kept;
        }
        self.flags.stop.store(true, Ordering::Release);
        // NOTE: the flag goes before the wake, so the thread sees it once it wakes. It
        // drops its end of the queue once it has restored the terminal, so the queue
        // ends then.
        self.wake();
        while let Some(read) = self.keys.recv().await {
            kept.extend(self.take(read));
        }
        self.finish().await;
        kept
    }

    /// Stops reading like [`stop`](Self::stop), but throws away input that is still
    /// unread before echo comes back: the rest of a password typed for a command that
    /// stopped reading must neither show nor reach the user's shell after `efr` exits.
    pub(crate) async fn stop_discarding(self) {
        self.flags.discard.store(true, Ordering::Release);
        self.finish().await;
    }

    async fn finish(self) {
        let KeyReader { keys, flags, done, wake, .. } = self;
        flags.stop.store(true, Ordering::Release);
        // NOTE: the queue goes first. A thread blocked on a full queue never looks at
        // the stop flag again; a closed queue ends its send, and so its loop.
        drop(keys);
        // A closed wake pipe wakes a thread that waits in `poll`, after the stop flag.
        drop(wake);
        // The thread drops its end once it has restored the terminal; an error only
        // means it is gone.
        let _ = done.await;
    }
}

/// How many times a mark counts again when the thread read a key while it counted.
const COUNT_TRIES: usize = 4;

/// How many keys were typed so far: the keys that the thread took (`taken`) and the
/// bytes that wait in the terminal (`waiting`); `None` when the terminal cannot count.
///
/// The thread reads on while the count runs. `taken` goes first: a key that the thread
/// reads between the two counts is in neither of them, so the sum is short. In the
/// other order the key is in both, the sum is too high, and the first key typed after a
/// mark counts as typed before it. When `taken` changed during the count, the count
/// runs again, at most [`COUNT_TRIES`] times; then the short count stays.
fn typed_so_far(taken: impl Fn() -> u64, mut waiting: impl FnMut() -> Option<u64>) -> Option<u64> {
    let mut before = taken();
    let mut typed = before;
    for _ in 0..COUNT_TRIES {
        typed = before.saturating_add(waiting()?);
        let after = taken();
        if after == before {
            break;
        }
        before = after;
    }
    Some(typed)
}

/// The terminal on stdin.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TtyKeys {
    /// Stdin is a terminal.
    pub(crate) available: bool,
}

impl Keys for TtyKeys {
    fn available(&self) -> bool {
        self.available
    }

    fn start(&self) -> Result<KeyReader, CliError> {
        start_on(stdin()?, Typeahead::Discard)
    }

    fn keep(&self) -> Result<KeyReader, CliError> {
        start_on(stdin()?, Typeahead::Keep)
    }
}

/// A descriptor of the terminal on stdin, for the key thread.
fn stdin() -> Result<OwnedFd, CliError> {
    rustix::io::dup(io::stdin())
        .map_err(|errno| CliError::Terminal { source: io::Error::from(errno) })
}

/// What happens to the keys typed before the key thread starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Typeahead {
    /// They are thrown away: a question is answered only by keys typed after it.
    Discard,
    /// They are read first: the input row takes them.
    Keep,
}

/// Starts the key thread on the terminal `fd`.
pub(crate) fn start_on(fd: OwnedFd, typeahead: Typeahead) -> Result<KeyReader, CliError> {
    let (sender, keys) = mpsc::channel(KEY_QUEUE);
    let (finished, done) = oneshot::channel();
    let flags = Arc::new(Flags::default());
    // NOTE: without it, a mark waits for the thread, as it did before marks counted.
    let tty = rustix::io::dup(&fd).ok();
    // NOTE: both ends never block: the thread empties its end until nothing is left, and
    // a full pipe wakes the thread already, so a wake that does not fit can go.
    let (woken, wake) = rustix::pipe::pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)
        .map_err(|errno| CliError::Terminal { source: io::Error::from(errno) })?;
    let thread_flags = Arc::clone(&flags);
    efr_stdx::thread::spawn_named("efr-keys", THREAD_STACK, move || {
        if let Err(error) = read_keys(&fd, &woken, &sender, &thread_flags, typeahead) {
            tracing::debug!(%error, "reading keys from the terminal failed");
        }
        drop(finished);
    })
    .map_err(|source| CliError::Terminal { source: io::Error::other(source) })?;
    Ok(KeyReader {
        keys,
        flags,
        threaded: true,
        confirms: true,
        flushing: false,
        marking: false,
        tty,
        received: 0,
        mark_end: 0,
        last_before: false,
        wake: Some(wake),
        done,
    })
}

/// Reads keys from `fd` in non-canonical mode until `stop` is set or the consumer is
/// gone, then restores the terminal's settings, first throwing away unread input when
/// `discard` is set. The thread waits on `fd` and on `woken`, the read end of the wake
/// pipe.
fn read_keys(
    fd: &OwnedFd,
    woken: &OwnedFd,
    keys: &mpsc::Sender<Read>,
    flags: &Flags,
    typeahead: Typeahead,
) -> io::Result<()> {
    let saved = tcgetattr(fd)?;
    // NOTE: one reader starts one thread, so the settings are set once.
    let _ = flags.saved.set(saved.clone());
    let mut keyed = saved.clone();
    keyed.local_modes.remove(LocalModes::ICANON | LocalModes::ECHO);
    // Enter sends a carriage return and Ctrl+J a newline; the map would make them one.
    keyed.input_modes.remove(InputModes::ICRNL);
    // NOTE: a read never waits. The thread waits in `poll`, where a wake reaches it at
    // once; a read that waits would hold a stop until its timeout.
    keyed.special_codes[SpecialCodeIndex::VMIN] = 0;
    keyed.special_codes[SpecialCodeIndex::VTIME] = 0;
    if typeahead == Typeahead::Discard {
        // Typeahead goes first, so once the mode has changed every key read was typed
        // after the question appeared.
        tcflush(fd, QueueSelector::IFlush)?;
    }
    tcsetattr(fd, OptionalActions::Now, &keyed)?;
    let _restore = Restore { fd: fd.as_fd(), saved, discard: &flags.discard };
    while !flags.stop.load(Ordering::Acquire) {
        if flags.reapply.swap(false, Ordering::AcqRel) {
            tcsetattr(fd, OptionalActions::Now, &keyed)?;
        }
        if flags.flush.swap(false, Ordering::AcqRel) {
            tcflush(fd, QueueSelector::IFlush)?;
            if keys.blocking_send(Read::Flushed).is_err() {
                break;
            }
        }
        if flags.mark.swap(false, Ordering::AcqRel) && !send_waiting(fd, keys, flags)? {
            break;
        }
        let hangup = match wait(fd, woken, None)? {
            Woke::Terminal { hangup } => hangup,
            Woke::Flags | Woke::Timeout => continue,
            Woke::Gone => break,
        };
        // NOTE: a stop that came while the thread waited takes no byte more, also when
        // its wake did not arrive yet: what is typed after it is the shell's.
        if flags.stop.load(Ordering::Acquire) {
            break;
        }
        let Some(byte) = read_byte(fd)? else {
            // NOTE: a terminal that hung up has nothing more to read, and `poll` says so
            // at once each time.
            if hangup {
                break;
            }
            continue;
        };
        flags.taken.fetch_add(1, Ordering::AcqRel);
        let sent = if byte == ESC {
            match after_escape(fd, woken, flags)? {
                None => keys.blocking_send(Read::Key(Key::Esc)),
                Some(next) => {
                    flags.taken.fetch_add(1, Ordering::AcqRel);
                    keys.blocking_send(Read::Key(Key::Byte(ESC)))
                        .and_then(|()| keys.blocking_send(Read::Key(Key::Byte(next))))
                }
            }
        } else {
            keys.blocking_send(Read::Key(Key::Byte(byte)))
        };
        if sent.is_err() {
            break;
        }
    }
    Ok(())
}

/// The byte after an escape byte, when one comes within [`ESC_WAIT`]: the rest of an
/// escape sequence comes in the same write. `None` means the Esc key. A wake ends the
/// wait early: a stop takes no byte more, and a flush, a mark or a resume takes the
/// byte that already came, if any, and the loop then does what the flags say.
fn after_escape(fd: &OwnedFd, woken: &OwnedFd, flags: &Flags) -> io::Result<Option<u8>> {
    loop {
        match wait(fd, woken, Some(&ESC_WAIT))? {
            _ if flags.stop.load(Ordering::Acquire) => return Ok(None),
            Woke::Terminal { hangup } => match read_byte(fd)? {
                Some(next) => return Ok(Some(next)),
                None if hangup => return Ok(None),
                None => {}
            },
            Woke::Flags => return read_byte(fd),
            Woke::Timeout | Woke::Gone => return Ok(None),
        }
    }
}

/// What ended a wait of the key thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Woke {
    /// The terminal has input, or it hung up (`hangup`).
    Terminal { hangup: bool },
    /// The consumer woke the thread, or a signal did: the flags may have changed. The
    /// wake pipe is empty again.
    Flags,
    /// The consumer closed its end of the wake pipe: it is gone.
    Gone,
    /// The time of the wait passed without either.
    Timeout,
}

/// Waits until the terminal `fd` has input or a wake comes on `woken`, for at most
/// `timeout` (`None`: no limit). A wake goes first, so the flags can stop the thread
/// before it reads.
fn wait(fd: &OwnedFd, woken: &OwnedFd, timeout: Option<&Timespec>) -> io::Result<Woke> {
    let mut fds = [PollFd::new(fd, PollFlags::IN), PollFd::new(woken, PollFlags::IN)];
    match rustix::event::poll(&mut fds, timeout) {
        Ok(0) => return Ok(Woke::Timeout),
        Ok(_) => {}
        // NOTE: a signal, such as SIGWINCH, ends the wait; the loop looks at its flags
        // and waits again.
        Err(Errno::INTR) => return Ok(Woke::Flags),
        Err(errno) => return Err(errno.into()),
    }
    if !fds[1].revents().is_empty() {
        return drain(woken);
    }
    let revents = fds[0].revents();
    if revents.contains(PollFlags::NVAL) {
        return Err(Errno::BADF.into());
    }
    Ok(Woke::Terminal { hangup: revents.intersects(PollFlags::HUP | PollFlags::ERR) })
}

/// Reads every byte of the wake pipe `woken`, so the next wait waits again.
fn drain(woken: &OwnedFd) -> io::Result<Woke> {
    let mut bytes = [0_u8; 16];
    loop {
        match rustix::io::read(woken, &mut bytes) {
            Ok(0) => return Ok(Woke::Gone),
            Ok(_) | Err(Errno::INTR) => {}
            Err(Errno::AGAIN) => return Ok(Woke::Flags),
            Err(errno) => return Err(errno.into()),
        }
    }
}

/// Sends every byte that waits in `fd` now, each as a byte (an escape byte too), then
/// [`Read::Marked`]. False when the consumer is gone.
fn send_waiting(fd: &OwnedFd, keys: &mpsc::Sender<Read>, flags: &Flags) -> io::Result<bool> {
    // NOTE: a terminal that cannot count its input marks at once; the keys typed before
    // then come after the mark, as they did before marks existed.
    let waiting = rustix::io::ioctl_fionread(fd).unwrap_or(0);
    for _ in 0..waiting {
        let Some(byte) = read_byte(fd)? else {
            break;
        };
        flags.taken.fetch_add(1, Ordering::AcqRel);
        if keys.blocking_send(Read::Key(Key::Byte(byte))).is_err() {
            return Ok(false);
        }
    }
    Ok(keys.blocking_send(Read::Marked).is_ok())
}

/// One byte from `fd`, or `None` when no byte waits there now: in the key mode a read
/// never waits (`VMIN` 0, `VTIME` 0).
fn read_byte(fd: &OwnedFd) -> io::Result<Option<u8>> {
    let mut byte = [0_u8; 1];
    match rustix::io::read(fd, &mut byte) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(byte[0])),
        Err(Errno::INTR | Errno::AGAIN) => Ok(None),
        Err(errno) => Err(errno.into()),
    }
}

/// Puts the terminal's settings back when the key loop ends, however it ends.
struct Restore<'fd> {
    fd: std::os::fd::BorrowedFd<'fd>,
    saved: Termios,
    discard: &'fd AtomicBool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        // NOTE: before the settings: once echo is back, a key that is still queued
        // would show, and after `efr` exits the user's shell would read it.
        if self.discard.load(Ordering::Acquire)
            && let Err(error) = tcflush(self.fd, QueueSelector::IFlush)
        {
            tracing::warn!(%error, "unread input could not be discarded");
        }
        if let Err(error) = tcsetattr(self.fd, OptionalActions::Now, &self.saved) {
            tracing::warn!(%error, "the terminal's settings could not be restored");
        }
    }
}

#[cfg(test)]
mod tests;
