//! The one public error type of the crate.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use efr_stdx::StdxError;
use efr_store::StoreError;
use serde_json::Value;

/// Every way a test helper can fail.
///
/// Variants carry the data a test needs to see what went wrong (the path, the line).
/// The message names what failed in one sentence and leaves the source's text to the
/// `source()` chain.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TestSupportError {
    /// The temporary directory for a test could not be created.
    #[error("could not create a temporary directory")]
    CreateTempDir {
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// The real path of a temporary directory could not be found.
    #[error("could not resolve the temporary directory {}", .path.display())]
    ResolveTempDir {
        /// The directory as created.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// A directory inside the temporary tree could not be created.
    #[error("could not create the directory {}", .path.display())]
    CreateDir {
        /// The directory.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// A directory to create in the temporary tree is named by a path that could leave
    /// the tree.
    #[error("{} is not a relative path inside the temporary tree", .path.display())]
    OutsideTree {
        /// The path as given.
        path: PathBuf,
    },

    /// The temporary tree does not make valid efr roots.
    #[error("the temporary directories are not valid efr roots")]
    Dirs {
        /// The error from `efr-stdx`.
        #[source]
        source: StdxError,
    },

    /// The store could not be opened.
    #[error("could not open the store")]
    OpenStore {
        /// The error from `efr-store`.
        #[source]
        source: StoreError,
    },

    /// A batch of a corpus could not be appended to the store.
    #[error("could not write to the store")]
    WriteStore {
        /// The error from `efr-store`.
        #[source]
        source: StoreError,
    },

    /// A store file of a corpus could not be copied or moved into place.
    #[error("could not write the store file {}", .path.display())]
    StoreFile {
        /// The file.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// The migrations of `efr-store`, whose hash names a cached corpus file, could not
    /// be read.
    #[error("could not read the migrations {}", .path.display())]
    ReadMigrations {
        /// The migration dir or file.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// A read from the store failed.
    #[error("could not read the store")]
    ReadStore {
        /// The error from `efr-store`.
        #[source]
        source: StoreError,
    },

    /// A transcript file could not be read.
    #[error("could not read the transcript {}", .path.display())]
    ReadTranscript {
        /// The file.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// A transcript file holds an invalid record.
    #[error("the transcript {} is invalid", .path.display())]
    InvalidTranscript {
        /// The file.
        path: PathBuf,
        /// What is wrong, with its line.
        #[source]
        source: Box<TestSupportError>,
    },

    /// A transcript line is not a JSON object with the record members.
    #[error("line {line} of the transcript is not a valid record")]
    RecordSyntax {
        /// The line, from 1.
        line: usize,
        /// The JSON error, which names an unknown member or a member of the wrong type.
        #[source]
        source: serde_json::Error,
    },

    /// A transcript line breaks the rules of its record kind.
    #[error("line {line} of the transcript is invalid: {problem}")]
    InvalidRecord {
        /// The line, from 1.
        line: usize,
        /// What is wrong.
        problem: &'static str,
    },

    /// A provider record holds something the replay provider cannot read: a request
    /// body that is not an `efr_provider::Request`, or answer data that is not JSON, a
    /// `ProviderEvent` or an error record.
    #[error("line {line} of the transcript is not a valid provider record")]
    ProviderRecord {
        /// The line, from 1.
        line: usize,
        /// The JSON error.
        #[source]
        source: serde_json::Error,
    },

    /// The replay provider got a request after the last exchange of its transcript.
    #[error("the replay provider got a request after the last provider_request of its transcript")]
    UnexpectedRequest {
        /// The request, redacted.
        request: Value,
    },

    /// A request differs from the `provider_request` record it was compared with.
    #[error(
        "the request does not match the provider_request at line {line}; the first difference \
         is at {pointer:?}"
    )]
    RequestMismatch {
        /// The line of the record.
        line: usize,
        /// The JSON pointer of the first difference; empty when the whole request
        /// differs.
        pointer: String,
        /// The record's body, redacted.
        expected: Value,
        /// The request, redacted.
        actual: Value,
    },

    /// The replay ended with exchanges of the transcript that were never requested.
    #[error(
        "the replay provider served {served} requests, but its transcript has {remaining} \
         more, the next at line {next_line}"
    )]
    UnusedRequests {
        /// The requests that matched.
        served: usize,
        /// The exchanges left.
        remaining: usize,
        /// The line of the next `provider_request` record.
        next_line: usize,
    },

    /// A Unix socket of a fake server could not be bound.
    #[error("could not bind the socket {}", .path.display())]
    BindSocket {
        /// The socket.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// A condition a test waited for did not hold within the real time limit.
    #[error("gave up waiting for {what} after {limit:?}")]
    TimedOut {
        /// What the test waited for.
        what: String,
        /// The real time it waited.
        limit: Duration,
    },

    /// A board of the design has no frame of that number in the fixtures.
    #[error("the design has no frame {frame} of the board {board}")]
    NoDesignFrame {
        /// The board, such as `TM-Calls`.
        board: String,
        /// The number of the frame.
        frame: u32,
    },

    /// A frame of the design is drawn in one depth only, and no truecolor frame is
    /// there to derive another depth from.
    #[error("the frame {frame} of the board {board} has no truecolor frame to derive a depth from")]
    NoDesignDepth {
        /// The board.
        board: String,
        /// The number of the frame.
        frame: u32,
    },

    /// A truecolor frame of the design has a colour that the table of the depths does
    /// not know.
    #[error(
        "the frame {frame} of the board {board} has the colour {colour}, which no depth table names"
    )]
    NoDesignColour {
        /// The board.
        board: String,
        /// The number of the frame.
        frame: u32,
        /// The colour.
        colour: String,
    },

    /// A fixture of the design could not be read.
    #[error("could not read the design frames {}", .path.display())]
    ReadDesign {
        /// The file.
        path: PathBuf,
        /// The error from the file system.
        #[source]
        source: io::Error,
    },

    /// A fixture of the design is not in the form that `cargo xtask design-frames`
    /// writes.
    #[error("the design frames {} are not valid", .path.display())]
    DesignSyntax {
        /// The file.
        path: PathBuf,
        /// The JSON error.
        #[source]
        source: serde_json::Error,
    },

    /// No plain frame of the Lanes build has that name ([`crate::design::LANES_FRAMES`]).
    #[error("the design has no Lanes frame named {name}")]
    NoLanesFrame {
        /// The name, such as `rex-100`.
        name: String,
    },

    /// No row of a frame starts with the text that a test looked for.
    #[error("no row of the frame {frame} starts with {start:?}")]
    NoDesignRow {
        /// The frame: its board and number, or its name.
        frame: String,
        /// The start of the row.
        start: String,
    },

    /// A fixture was looked up from a source file that is not inside a crate on disk.
    #[error("could not find the crate that holds {}", .source_file.display())]
    NoCrateForSource {
        /// The source file, as `file!()` gave it.
        source_file: PathBuf,
    },
}

#[cfg(test)]
mod tests;
