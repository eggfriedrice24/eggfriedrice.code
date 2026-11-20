//! Fakes of the tests of both providers: a clock whose sleeps end at once, a random
//! source, the shell tool, a stream of server-sent events, the headers of a response
//! and the attachments of the converter tests. Only the tests share them; the code of
//! the two providers shares nothing.
//!
//! The clock stays here instead of coming from `efr-test-support`: its `TestClock` can
//! stand in only for a clock that a test moves, not for one whose sleeps end at once.

use std::future::ready;
use std::sync::Mutex;
use std::time::Duration;

use efr_http::{HeaderMap, HeaderName, HeaderValue, SseDecoder, SseEvent};
use efr_protocol::{Attachment, AttachmentKind, AttachmentOrigin, SentForm};
use efr_provider::{AttachmentPart, EncodedBytes, ToolDefinition};
use efr_stdx::rng::Rng;
use efr_stdx::time::{Clock, Sleep};
use efr_test_support::attachments;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

/// The instant the fake clock starts at: 2026-10-04T12:00:00Z.
pub(crate) fn start() -> Timestamp {
    Timestamp::from_second(1_791_115_200).unwrap()
}

/// A clock whose sleeps finish at once and move `now` forward by their duration.
#[derive(Debug)]
pub(crate) struct InstantClock {
    now: Mutex<Timestamp>,
    sleeps: Mutex<Vec<Duration>>,
}

impl InstantClock {
    pub(crate) fn new() -> Self {
        InstantClock { now: Mutex::new(start()), sleeps: Mutex::new(Vec::new()) }
    }

    /// Every sleep so far, in order.
    pub(crate) fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.lock().unwrap().clone()
    }
}

impl Clock for InstantClock {
    fn now(&self) -> Timestamp {
        *self.now.lock().unwrap()
    }

    fn sleep(&self, duration: Duration) -> Sleep {
        self.sleeps.lock().unwrap().push(duration);
        let mut now = self.now.lock().unwrap();
        *now = now.checked_add(SignedDuration::try_from(duration).unwrap()).unwrap();
        Box::pin(ready(()))
    }
}

/// A generator that always draws the same number.
#[derive(Debug)]
pub(crate) struct FixedRng(pub(crate) u64);

impl Rng for FixedRng {
    fn fill_bytes(&self, dest: &mut [u8]) {
        for (index, byte) in dest.iter_mut().enumerate() {
            *byte = self.0.to_le_bytes()[index % 8];
        }
    }

    fn next_u64(&self) -> u64 {
        self.0
    }
}

/// The shell tool of the requests of the tests.
pub(crate) fn shell_tool() -> ToolDefinition {
    ToolDefinition::function(
        "shell",
        "Run a command in the user's shell.",
        json!({
            "type": "object",
            "properties": {"command": {"type": "string"}},
            "required": ["command"],
        }),
    )
}

/// The events of a stream made of `events`, each sent under its own `type` as the event
/// name, the way the Messages API and the Responses API frame them.
pub(crate) fn sse(events: &[Value]) -> Vec<SseEvent> {
    let mut text = String::new();
    for event in events {
        let kind = event["type"].as_str().unwrap_or("message");
        text.push_str(&format!("event: {kind}\ndata: {event}\n\n"));
    }
    SseDecoder::new().push(text.as_bytes()).unwrap()
}

/// The time of the responses of the tests of the rate limit headers.
pub(crate) const NOW: &str = "2026-11-14T14:00:00Z";

/// The headers of a response, from their names and values.
pub(crate) fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    headers
}

/// The instant that `text` names.
pub(crate) fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

/// The base64 text of every part with data.
pub(crate) const DATA: &str = "iVBORw0KGgo=";

/// The image `a1`: a screenshot of the user's `@path`, which goes as a JPEG of 2000 px.
pub(crate) fn image(data: bool) -> AttachmentPart {
    part(
        Attachment {
            name: "shot.png".to_owned(),
            bytes: 2_100_000,
            origin: AttachmentOrigin::Path { path: "/home/u/shot.png".into() },
            copy: Some("/s/attachments/a1-shot.png".into()),
            sent: Some(SentForm {
                media_type: "image/jpeg".to_owned(),
                bytes: 400_000,
                width: Some(2000),
                height: Some(1000),
            }),
            ..attachments::image(1, 3000, 1500)
        },
        data,
    )
}

/// The PDF `a2` of the phone.
pub(crate) fn pdf(data: bool) -> AttachmentPart {
    part(
        Attachment {
            name: "report.pdf".to_owned(),
            media_type: "application/pdf".to_owned(),
            bytes: 90_000,
            sha256: "cd".repeat(32),
            kind: AttachmentKind::Pdf { pages: Some(3) },
            origin: AttachmentOrigin::Phone,
            copy: Some("/s/attachments/a2-report.pdf".into()),
            sent: Some(SentForm {
                media_type: "application/pdf".to_owned(),
                bytes: 90_000,
                width: None,
                height: None,
            }),
            ..attachments::image(2, 1, 1)
        },
        data,
    )
}

/// The image `a3` that `read_file` read.
pub(crate) fn tool_image(data: bool) -> AttachmentPart {
    part(
        Attachment {
            name: "plot.png".to_owned(),
            sha256: "ef".repeat(32),
            origin: AttachmentOrigin::Tool { path: "/home/u/plot.png".into() },
            ..attachments::image(3, 64, 32)
        },
        data,
    )
}

fn part(attachment: Attachment, data: bool) -> AttachmentPart {
    AttachmentPart { attachment, data: data.then(|| EncodedBytes::new(DATA)) }
}
