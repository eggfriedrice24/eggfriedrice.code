//! A job's output (efr's auto spec, section 3.18): efrd reads the launcher's stdout, a
//! pipe, and writes `$SCRATCH/jobs/<id>.out` itself.
//!
//! The file keeps the first [`HEAD_BYTES`] of the output and the rest after them. When
//! the rest passes [`REST_BYTES`], efrd writes a new file with the head, the line
//! `[N bytes omitted]` and the last [`KEEP_BYTES`], and renames it over the old one, so
//! a reader never sees half a file. Every open goes below the descriptor of
//! `$SCRATCH/jobs` with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`: a link that a call
//! planted is never followed. Every contained call sees `$SCRATCH/jobs` read-only, so no
//! command can cut, change or replace an output.
//!
//! The same reader keeps the last [`TAIL_BYTES`] for the job's end, and splits the
//! output into lines of at most [`MAX_LINE_BYTES`] for a `watch` pattern. It puts each
//! line that matches into the job's [`MatchWindow`], which keeps the first
//! [`BATCH_HEAD`] and the last [`BATCH_TAIL`] lines of a batch and counts the lines
//! between them, so a burst of lines holds a fixed amount of memory. Once the watch is
//! over, the window is closed and the reader does no more pattern work. The reading of a
//! batch ([`Matched::reading`], with [`masked`]) tells the follower whether it repeats
//! the last batch that woke the model. A write that
//! fails (a full disk, a refused open) stops the file, never the reader: it drains the
//! pipe to its end, so the job never blocks on a full pipe, and the end says
//! `output_truncated`.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::{self, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::FileExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use efr_protocol::{BATCH_HEAD, BATCH_TAIL};
use rustix::fs::{Mode, OFlags, ResolveFlags};
use tokio::sync::{Notify, watch};

use crate::sandbox::fs::DaemonFs;

/// The bytes at the start of the output that the file always keeps.
pub(crate) const HEAD_BYTES: u64 = 1024 * 1024;

/// The bytes after the head that the file holds before efrd cuts it.
pub(crate) const REST_BYTES: u64 = 16 * 1024 * 1024;

/// The last bytes of the output that a cut file keeps.
pub(crate) const KEEP_BYTES: u64 = 8 * 1024 * 1024;

/// The last bytes of the output that the end of a job names.
pub(crate) const TAIL_BYTES: usize = 8 * 1024;

/// The last lines of the output that the end of a job names.
pub(crate) const TAIL_LINES: usize = 50;

/// The longest line that a watch pattern reads; the rest of a longer line is cut.
pub(crate) const MAX_LINE_BYTES: usize = 4 * 1024;

/// The longest watch pattern, in characters.
pub(crate) const MAX_PATTERN_CHARS: usize = efr_protocol::Watch::MAX_PATTERN_CHARS;

/// The largest compiled watch pattern.
const PATTERN_SIZE_LIMIT: usize = 1024 * 1024;

/// How many bytes the reader takes from the pipe at a time.
const READ_CHUNK: usize = 64 * 1024;

/// The stack of a reader thread: its loop is shallow.
const READER_STACK: usize = 256 * 1024;

/// The sizes of the output file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The head that the file always keeps.
    pub(crate) head: u64,
    /// The bytes after the head before a cut.
    pub(crate) rest: u64,
    /// The last bytes that a cut keeps.
    pub(crate) keep: u64,
}

impl Limits {
    /// The sizes of efrd: [`HEAD_BYTES`], [`REST_BYTES`] and [`KEEP_BYTES`].
    pub(crate) const DEFAULT: Limits =
        Limits { head: HEAD_BYTES, rest: REST_BYTES, keep: KEEP_BYTES };
}

/// The output file of one job, below the descriptor of `$SCRATCH/jobs`.
#[derive(Debug)]
pub(crate) struct OutputFile {
    dir: OwnedFd,
    name: OsString,
    file: File,
    limits: Limits,
    /// The bytes of the head in the file.
    head: u64,
    /// The bytes of the `[N bytes omitted]` line in the file, 0 before the first cut.
    marker: u64,
    /// The bytes after the head and the marker.
    body: u64,
    /// The bytes that cuts left out, in all.
    omitted: u64,
}

impl OutputFile {
    /// Creates `name` (0600) in `$SCRATCH/jobs` of `scratch`, whose dir efrd made
    /// ([`make_dir`]). An old file of that name is cut to nothing.
    pub(crate) fn create(scratch: &Path, name: &str, limits: Limits) -> io::Result<OutputFile> {
        let dir = crate::owned_dir::open(scratch, efr_sandbox::JOB_DIR)?;
        let file = open_beneath(&dir, OsStr::new(name), OFlags::TRUNC)?;
        Ok(OutputFile {
            dir,
            name: OsString::from(name),
            file,
            limits,
            head: 0,
            marker: 0,
            body: 0,
            omitted: 0,
        })
    }

    /// Adds `bytes` at the end; cuts the file when its rest passes the limit.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        let len = bytes.len() as u64;
        let to_head = len.min(self.limits.head.saturating_sub(self.head));
        self.head += to_head;
        self.body += len - to_head;
        if self.body > self.limits.rest {
            self.cut()?;
        }
        Ok(())
    }

    /// Writes a new file with the head, the marker and the last bytes of the body,
    /// and renames it over the old one.
    fn cut(&mut self) -> io::Result<()> {
        let keep = self.limits.keep.min(self.body);
        self.omitted += self.body - keep;
        let marker = format!("\n[{} bytes omitted]\n", self.omitted);
        let mut temp_name = self.name.clone();
        temp_name.push(".tmp");
        let mut temp = open_beneath(&self.dir, &temp_name, OFlags::TRUNC)?;
        copy_range(&self.file, 0, self.head, &mut temp)?;
        temp.write_all(marker.as_bytes())?;
        let from = self.head + self.marker + self.body - keep;
        copy_range(&self.file, from, keep, &mut temp)?;
        rustix::fs::renameat(&self.dir, temp_name.as_os_str(), &self.dir, self.name.as_os_str())?;
        self.file = temp;
        self.marker = marker.len() as u64;
        self.body = keep;
        Ok(())
    }
}

/// Copies `len` bytes of `from` at `offset` to the end of `to`.
fn copy_range(from: &File, offset: u64, len: u64, to: &mut File) -> io::Result<()> {
    let mut buffer = vec![0_u8; READ_CHUNK];
    let mut done = 0_u64;
    while done < len {
        let want = usize::try_from((len - done).min(READ_CHUNK as u64)).unwrap_or(READ_CHUNK);
        let read = from.read_at(&mut buffer[..want], offset + done)?;
        if read == 0 {
            break;
        }
        to.write_all(&buffer[..read])?;
        done += read as u64;
    }
    Ok(())
}

/// Opens `name` below `dir` for reading and writing (0600), with `extra` flags.
fn open_beneath(dir: &OwnedFd, name: &OsStr, extra: OFlags) -> io::Result<File> {
    // NOTE: read and write: a cut copies the head and the end of the file it replaces.
    let flags = OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NOFOLLOW | extra;
    let fd = rustix::fs::openat2(
        dir,
        name,
        flags,
        Mode::from_raw_mode(0o600),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
    )?;
    Ok(File::from(fd))
}

/// Makes `$SCRATCH/jobs` of `scratch` with efrd's marker file ([`owned_dir::make`]).
/// It blocks.
///
/// [`owned_dir::make`]: crate::owned_dir::make
pub(crate) fn make_dir(scratch: &Path) -> io::Result<()> {
    crate::owned_dir::make(scratch, efr_sandbox::JOB_DIR)
}

/// A watch pattern, compiled once for the job.
#[derive(Debug, Clone)]
pub(crate) struct Matcher(regex::Regex);

impl Matcher {
    /// The pattern `pattern`, or what the model reads when it is too long or no regular
    /// expression.
    pub(crate) fn new(pattern: &str) -> Result<Matcher, String> {
        if pattern.chars().count() > MAX_PATTERN_CHARS {
            return Err(format!(
                "the watch pattern has more than {MAX_PATTERN_CHARS} characters; use a shorter one"
            ));
        }
        regex::RegexBuilder::new(pattern)
            .size_limit(PATTERN_SIZE_LIMIT)
            .build()
            .map(Matcher)
            .map_err(|error| {
                format!("the watch pattern is not a valid regular expression: {error}")
            })
    }

    fn is_match(&self, line: &str) -> bool {
        self.0.is_match(line)
    }
}

/// The lines of one batch of a watch: at most the first [`BATCH_HEAD`] and the last
/// [`BATCH_TAIL`] lines that matched, in order, and the count of the lines between them
/// that it leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Matched {
    /// The first line of the batch: a batch always has one.
    pub(crate) first: String,
    /// The lines after `first`.
    pub(crate) more: Vec<String>,
    pub(crate) dropped: u32,
}

impl Matched {
    /// All the lines of the batch, in order.
    pub(crate) fn into_lines(self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.more.len().saturating_add(1));
        lines.push(self.first);
        lines.extend(self.more);
        lines
    }

    /// The batch of `lines` with `dropped` left out; `None` with no line.
    #[cfg(test)]
    pub(crate) fn of(lines: Vec<String>, dropped: u32) -> Option<Self> {
        let mut lines = lines.into_iter();
        let first = lines.next()?;
        Some(Self { first, more: lines.collect(), dropped })
    }

    /// The reading of the batch, which tells whether it repeats an earlier batch of the
    /// watch (E2): a hash of its lines with their clock times and dates masked
    /// ([`masked`]), and of the count of the lines that it leaves out. The follower
    /// keeps this number, never the lines: a batch can be 20 long lines, for the life of
    /// the job.
    pub(crate) fn reading(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for line in std::iter::once(&self.first).chain(&self.more) {
            masked(line).hash(&mut hasher);
        }
        self.dropped.hash(&mut hasher);
        hasher.finish()
    }
}

/// What the follower of a watch hands the job's end.
#[derive(Debug, Default)]
pub(crate) struct WatchEnd {
    /// The batch that waited at the end, for the end notice.
    pub(crate) waiting: Option<Matched>,
    /// The batches since the last notice that repeated its reading and woke nobody.
    pub(crate) repeats: u32,
}

/// What a clock time or a date of a line reads as in [`masked`].
const TIME_MARK: &str = "<time>";

/// `line` with each clock time and date replaced by one mark, so that a line that a job
/// prints again with a new time reads the same: `12:04`, `9:05:59`, `12:04:59.123`,
/// `2026-12-14`, `2026-12-14T12:04:59Z` and `2026-12-14 12:04:59` each become
/// `<time>`. A time or a date never starts or ends next to a digit, and its fields must
/// be in range, so `8080:80`, `99:99` and a number such as `96%` stay as they are.
pub(crate) fn masked(line: &str) -> Cow<'_, str> {
    let bytes = line.as_bytes();
    let mut out: Option<String> = None;
    let (mut copied, mut at) = (0, 0);
    while at < bytes.len() {
        let starts = bytes[at].is_ascii_digit() && (at == 0 || !bytes[at - 1].is_ascii_digit());
        let found =
            if starts { date_at(&bytes[at..]).or_else(|| time_at(&bytes[at..])) } else { None };
        if let Some(len) = found {
            let out = out.get_or_insert_with(|| String::with_capacity(line.len()));
            out.push_str(&line[copied..at]);
            out.push_str(TIME_MARK);
            at += len;
            copied = at;
        } else {
            at += 1;
        }
    }
    match out {
        Some(mut out) => {
            out.push_str(&line[copied..]);
            Cow::Owned(out)
        }
        None => Cow::Borrowed(line),
    }
}

/// The length of the ISO date at the start of `bytes` (`2026-12-14`), with a clock time
/// after a `T` or a space; `None` when it starts with none.
fn date_at(bytes: &[u8]) -> Option<usize> {
    let year = digits(bytes, 4)?;
    let month = field(bytes, year, b'-', 1..=12)?;
    let day = field(bytes, month, b'-', 1..=31)?;
    let time = match bytes.get(day) {
        Some(b'T' | b' ') => time_at(&bytes[day + 1..]).map(|len| day + 1 + len),
        _ => None,
    };
    let end = time.unwrap_or(day);
    (!bytes.get(end).is_some_and(u8::is_ascii_digit)).then_some(end)
}

/// The length of the clock time at the start of `bytes`: `H:MM` or `HH:MM`, then
/// `:SS` and a fraction (`.123` or `,123`) when there are; `None` when it starts with
/// none.
fn time_at(bytes: &[u8]) -> Option<usize> {
    let hour = digits(bytes, 2).or_else(|| digits(bytes, 1))?;
    if !(0..=23).contains(&number(&bytes[..hour])) {
        return None;
    }
    let minute = field(bytes, hour, b':', 0..=59)?;
    let second = field(bytes, minute, b':', 0..=60).unwrap_or(minute);
    let mut end = second;
    if second > minute && matches!(bytes.get(end), Some(b'.' | b',')) {
        let fraction = bytes[end + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    (!bytes.get(end).is_some_and(u8::is_ascii_digit)).then_some(end)
}

/// The end of the two digits after `sep` at `at` in `bytes`, when they are a number in
/// `range`.
fn field(bytes: &[u8], at: usize, sep: u8, range: std::ops::RangeInclusive<u32>) -> Option<usize> {
    if bytes.get(at) != Some(&sep) {
        return None;
    }
    let len = digits(&bytes[at + 1..], 2)?;
    range.contains(&number(&bytes[at + 1..at + 1 + len])).then_some(at + 1 + len)
}

/// `count` when `bytes` starts with `count` ASCII digits and no more.
fn digits(bytes: &[u8], count: usize) -> Option<usize> {
    let run = bytes.iter().take_while(|byte| byte.is_ascii_digit()).count();
    (run == count).then_some(count)
}

/// The number that the ASCII digits `bytes` write.
fn number(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |sum, byte| sum * 10 + u32::from(byte - b'0'))
}

/// The matched lines of a job that no notice told yet. The reader thread puts lines in;
/// the job's follower takes them out once per batch. The lock is held for one push or
/// one take, never across an await.
#[derive(Debug, Default)]
pub(crate) struct MatchWindow {
    window: Mutex<Window>,
    /// Notified when a line comes into an empty window.
    added: Notify,
    /// True once the watch is over: the window takes no more lines. It changes only
    /// under the lock of `window`, so a push and the last take agree; the reader also
    /// reads it without the lock, before any pattern work on a line.
    closed: AtomicBool,
    /// The lines that the reader checked against the pattern: a test seam.
    #[cfg(test)]
    pub(crate) checked: std::sync::atomic::AtomicUsize,
}

#[derive(Debug, Default)]
struct Window {
    head: Vec<String>,
    tail: VecDeque<String>,
    /// The lines between `head` and `tail` that the window left out.
    dropped: u32,
}

impl MatchWindow {
    /// Puts `line` in: into the head while it has room, else into the tail, whose
    /// oldest line a full tail drops. False when the window is closed.
    fn push(&self, line: &str) -> bool {
        let first = {
            let mut window = self.lock();
            let window = &mut *window;
            if self.is_closed() {
                return false;
            }
            let first = window.head.is_empty();
            if window.head.len() < BATCH_HEAD {
                window.head.push(line.to_owned());
            } else if window.tail.len() < BATCH_TAIL {
                window.tail.push_back(line.to_owned());
            } else if let Some(mut oldest) = window.tail.pop_front() {
                // NOTE: a burst reuses the buffer of the line that it drops.
                oldest.clear();
                oldest.push_str(line);
                window.tail.push_back(oldest);
                window.dropped = window.dropped.saturating_add(1);
            }
            first
        };
        // NOTE: only the first line of a batch wakes the follower; the others wait for
        // the take of that batch. A burst costs one wakeup, and no wakeup is left over
        // for a batch that was taken.
        if first {
            self.added.notify_one();
        }
        true
    }

    /// Takes the lines out; `None` when no line waits. When `close` and lines wait, the
    /// window closes in the same step, so no line comes in after the last batch.
    pub(crate) fn take(&self, close: bool) -> Option<Matched> {
        self.take_with(|_| close)
    }

    /// [`take`](Self::take), where `close` decides from the batch whether the window
    /// closes. It runs under the lock of the window, so no line comes in between the
    /// take and the close: a batch that spends no wake leaves the window open.
    pub(crate) fn take_with(&self, close: impl FnOnce(&Matched) -> bool) -> Option<Matched> {
        let mut window = self.lock();
        let mut head = std::mem::take(&mut window.head).into_iter();
        let first = head.next()?;
        // NOTE: the collect keeps the buffer of the head.
        let mut more: Vec<String> = head.collect();
        more.extend(window.tail.drain(..));
        let dropped = std::mem::take(&mut window.dropped);
        let batch = Matched { first, more, dropped };
        if close(&batch) {
            self.closed.store(true, Ordering::Relaxed);
        }
        Some(batch)
    }

    /// Waits until a line came into the empty window; at once when one came since the
    /// last wait.
    pub(crate) async fn added(&self) {
        self.added.notified().await;
    }

    /// True when no line waits for a take: a test seam.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.lock().head.is_empty()
    }

    /// True once the window is closed: the watch is over.
    pub(crate) fn is_closed(&self) -> bool {
        // NOTE: Relaxed is enough: the lock of the window orders the store and the
        // load of a push, and a reader that sees the close late only checks a few more
        // lines.
        self.closed.load(Ordering::Relaxed)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Window> {
        // NOTE: a push and a take each leave the window whole, so a poisoned lock still
        // holds a usable one.
        self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a job's reader knows so far; the job and the tools read it while the job runs.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    /// The bytes that the job wrote to its output.
    pub(crate) bytes: u64,
    /// The last [`TAIL_BYTES`] of the output.
    tail: VecDeque<u8>,
    /// True when the file holds less than the output, such as on a full disk.
    pub(crate) truncated: bool,
}

impl Progress {
    /// The last [`TAIL_LINES`] lines of the output, within [`TAIL_BYTES`].
    pub(crate) fn tail(&self) -> String {
        let bytes: Vec<u8> = self.tail.iter().copied().collect();
        last_lines(&bytes, TAIL_LINES)
    }

    fn take(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len() as u64;
        let start = bytes.len().saturating_sub(TAIL_BYTES);
        self.tail.extend(&bytes[start..]);
        let over = self.tail.len().saturating_sub(TAIL_BYTES);
        self.tail.drain(..over);
    }
}

/// The last `lines` lines of `bytes` as text, with no last empty line.
pub(crate) fn last_lines(bytes: &[u8], lines: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_suffix('\n').unwrap_or(&text);
    if text.is_empty() {
        return String::new();
    }
    let kept: Vec<&str> = text.rsplit('\n').take(lines).collect();
    kept.into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// The shared view of a job's output, and the end of its reader.
#[derive(Debug, Clone)]
pub(crate) struct Output {
    progress: Arc<Mutex<Progress>>,
    done: watch::Receiver<bool>,
}

impl Output {
    /// The bytes so far.
    pub(crate) fn bytes(&self) -> u64 {
        self.lock().bytes
    }

    /// The last lines so far.
    pub(crate) fn tail(&self) -> String {
        self.lock().tail()
    }

    /// True when the file holds less than the output.
    pub(crate) fn truncated(&self) -> bool {
        self.lock().truncated
    }

    /// Waits until the reader read the pipe to its end.
    pub(crate) async fn ended(&self) {
        let mut done = self.done.clone();
        let _ = done.wait_for(|done| *done).await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Progress> {
        // The counts are replaced whole, so a poisoned lock still holds usable ones.
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Splits the output into lines for a watch pattern.
#[derive(Debug, Default)]
struct Lines {
    line: Vec<u8>,
    /// True while the rest of a line longer than [`MAX_LINE_BYTES`] is dropped.
    cut: bool,
}

impl Lines {
    /// Feeds `bytes`, and hands each whole line to `each`.
    fn feed(&mut self, bytes: &[u8], each: &mut dyn FnMut(&[u8])) {
        for &byte in bytes {
            if byte == b'\n' {
                each(&self.line);
                self.line.clear();
                self.cut = false;
            } else if self.line.len() < MAX_LINE_BYTES {
                self.line.push(byte);
            } else {
                self.cut = true;
            }
        }
    }

    /// The last line, when the output did not end with a newline.
    fn finish(&mut self, each: &mut dyn FnMut(&[u8])) {
        if !self.line.is_empty() {
            each(&self.line);
            self.line.clear();
        }
    }
}

/// A line as text, cut to [`MAX_LINE_BYTES`] on a character boundary. A line of valid
/// UTF-8 is borrowed, so a line that does not match costs no copy.
fn line_text(line: &[u8]) -> Cow<'_, str> {
    let mut text = String::from_utf8_lossy(line);
    let end = text.floor_char_boundary(MAX_LINE_BYTES);
    match &mut text {
        Cow::Borrowed(borrowed) => *borrowed = &borrowed[..end],
        Cow::Owned(owned) => owned.truncate(end),
    }
    text
}

/// Starts the reader of `pipe` on a thread of its own: it writes `file` (when there is
/// one), keeps the tail, and puts each line that the matcher of `watch` matches into
/// its window until the window closes. The thread ends at the pipe's end.
pub(crate) fn spawn_reader(
    name: &str,
    mut pipe: impl io::Read + Send + 'static,
    file: Option<OutputFile>,
    watch: Option<(Matcher, Arc<MatchWindow>)>,
) -> io::Result<Output> {
    let progress = Arc::new(Mutex::new(Progress::default()));
    let (done_tx, done) = watch::channel(false);
    let shared = Arc::clone(&progress);
    if file.is_none() {
        shared.lock().unwrap_or_else(PoisonError::into_inner).truncated = true;
    }
    let mut file = file;
    let mut watch = watch;
    efr_stdx::thread::spawn_named(format!("job-{name}"), READER_STACK, move || {
        let mut buffer = vec![0_u8; READ_CHUNK];
        let mut lines = Lines::default();
        let mut send = |line: &[u8]| {
            let Some((matcher, window)) = &watch else { return };
            // NOTE: the watch is over: the rest of the output costs no pattern work.
            if window.is_closed() {
                watch = None;
                return;
            }
            #[cfg(test)]
            window.checked.fetch_add(1, Ordering::Relaxed);
            let text = line_text(line);
            if matcher.is_match(&text) && !window.push(&text) {
                watch = None;
            }
        };
        loop {
            let read = match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    tracing::warn!(%error, "reading a job's output failed");
                    break;
                }
            };
            let bytes = &buffer[..read];
            let mut failed = false;
            if let Some(out) = &mut file
                && let Err(error) = out.write(bytes)
            {
                tracing::warn!(%error, "a job's output file could not be written; the rest is dropped");
                failed = true;
            }
            if failed {
                file = None;
            }
            // NOTE: the lines before the count: a reader that sees the bytes of a line
            // finds its match in the window.
            lines.feed(bytes, &mut send);
            let mut progress = shared.lock().unwrap_or_else(PoisonError::into_inner);
            progress.take(bytes);
            progress.truncated |= failed;
        }
        lines.finish(&mut send);
        let _ = done_tx.send(true);
    })
    .map_err(io::Error::other)?;
    Ok(Output { progress, done })
}

/// What the `jobs` tool shows of an output file: from byte `offset` on, or else the
/// last `lines` lines, at most `max` bytes. It blocks.
pub(crate) fn read(
    path: &Path,
    offset: Option<u64>,
    lines: usize,
    max: usize,
) -> io::Result<String> {
    let mut file = File::from(DaemonFs::open(path, OFlags::RDONLY)?);
    let size = file.metadata()?.len();
    match offset {
        Some(offset) => {
            let mut buffer = vec![0_u8; max];
            let read = file.read_at(&mut buffer, offset.min(size))?;
            buffer.truncate(read);
            Ok(String::from_utf8_lossy(&buffer).into_owned())
        }
        None => {
            // NOTE: the last lines lie in the last bytes: up to `max` per line is more
            // than any tail the tool shows.
            let from = size.saturating_sub((max as u64).saturating_mul(4));
            let mut bytes = Vec::new();
            io::Seek::seek(&mut file, io::SeekFrom::Start(from))?;
            file.read_to_end(&mut bytes)?;
            let text = last_lines(&bytes, lines);
            let cut = efr_tools::truncate_middle(&text, max);
            Ok(cut.text)
        }
    }
}

/// The name of the output file of the job `id` in `$SCRATCH/jobs`.
pub(crate) fn file_name(id: &efr_protocol::JobId) -> String {
    format!("{id}.out")
}

/// `env` as the bytes of an `env` file: NUL-separated `NAME=value` entries.
pub(crate) fn env_bytes(env: &std::collections::BTreeMap<String, String>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, value) in env {
        bytes.extend_from_slice(OsStr::new(name).as_bytes());
        bytes.push(b'=');
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
    }
    bytes
}

#[cfg(test)]
mod tests;
