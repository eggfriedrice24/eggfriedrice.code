//! What the sandbox refused a running contained job (r015, plan 3.4), from facts only:
//! the kernel's count of the job's sends that found no route (`jobs/no_route.rs`) and
//! the refusals of efr's proxy so far.
//!
//! - The start answer of a job waits up to [`START_WAIT`], less when the job ends
//!   before ([`JobTable::start_answer`]). Then it says how the job stands and what the
//!   sandbox refused it in that time.
//! - Each watch notice holds the same facts ([`JobTable::watch_facts`]); the end notice
//!   holds the launcher's count.
//! - A job whose sends first find no route after its start answer gets one notice of
//!   its own ([`NoticeKind::Refused`]): efrd reads the count every [`REFUSAL_POLL`]
//!   until the first new send. The notice starts a turn as a watch notice does, and
//!   counts in the same limits. efr does not stop the job; the model decides.
//!
//! The counter belongs to a contained job in a network namespace of its own; a job in
//! the host's namespace, the exit child and a moved call have none.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use efr_conversation::{JobNoticeInput, NoticeBody, notice_text};
use efr_protocol::{Blocked, Event, JobFacts, JobInfo, NoticeKind};
use efr_store::Batch;
use efr_tools::{JobStartFacts, blocked_note, job_no_route_note, job_refused_text};

use super::no_route::Counter;
use super::{JobKey, JobTable, last_seq};

/// The longest wait of a job's start answer.
pub(crate) const START_WAIT: Duration = Duration::from_secs(2);

/// How often the start answer looks for the job's end and its network namespace.
const START_POLL: Duration = Duration::from_millis(100);

/// How often efrd reads the count of a running job until the first refused send after
/// its start answer.
pub(crate) const REFUSAL_POLL: Duration = Duration::from_secs(5);

/// The `/proc` of the machine, where the counter of a job lies.
const PROC: &str = "/proc";

/// What efrd knows and told of the refused sends of one running job.
#[derive(Debug)]
pub(crate) struct Refusals {
    /// The job's launcher, below which its network namespace lies.
    launcher: u32,
    /// True when the job reaches the network through efr's proxy.
    proxied: bool,
    /// The open counter, once efrd found the job's namespace.
    counter: Option<Arc<Mutex<Counter>>>,
    /// The highest count that the start answer or a notice told the model.
    told: u32,
    /// True once the notice of a refused send went: at most one for a job.
    noticed: bool,
}

impl Refusals {
    /// The facts of a job whose launcher is `launcher`, through efr's proxy when
    /// `proxied`.
    pub(crate) fn new(launcher: u32, proxied: bool) -> Self {
        Refusals { launcher, proxied, counter: None, told: 0, noticed: false }
    }
}

/// A job's start answer: how it stood after the wait, and what the sandbox refused it.
#[derive(Debug, Clone, Default)]
pub(crate) struct StartAnswer {
    /// The job as it ended, when it ended within the wait.
    pub(crate) ended: Option<JobInfo>,
    /// The refused sends and the hosts that the proxy refused in that time.
    pub(crate) facts: JobStartFacts,
    /// True when the job reaches the network through efr's proxy.
    pub(crate) proxied: bool,
}

/// The count of `counter` now, read on the blocking pool.
async fn read(counter: &Arc<Mutex<Counter>>) -> Option<u32> {
    let counter = Arc::clone(counter);
    tokio::task::spawn_blocking(move || {
        counter.lock().unwrap_or_else(PoisonError::into_inner).read()
    })
    .await
    .ok()
    .flatten()
}

/// True when the follower of a job's refused sends starts after its start answer: the
/// job runs on (`ended` is false) and the start answer told no refused send (`told` is
/// 0). The one notice of its own is for the first refused send after the start answer
/// (efr's r014 plan, 3.4, item 4); the model already read a count that the start answer
/// told, so a later rise of it starts no billed turn. Watch notices and the end notice
/// still tell the count.
fn follows(ended: bool, told: u32) -> bool {
    !ended && told == 0
}

/// The hosts of `blocked` as `host:port`, each once, in their order.
fn hosts(blocked: &[Blocked]) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for entry in blocked {
        let host = format!("{}:{}", entry.host, entry.port);
        if !entry.host.is_empty() && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

impl JobTable {
    /// The counter of the running job `key`: the one it has, or one that efrd opens
    /// now when the job's network namespace exists. `None` for a job with none.
    async fn counter(&self, key: JobKey) -> Option<Arc<Mutex<Counter>>> {
        let launcher = {
            let table = self.lock();
            let refusals = table.running.get(&key)?.refusals.as_ref()?;
            if let Some(counter) = &refusals.counter {
                return Some(Arc::clone(counter));
            }
            refusals.launcher
        };
        let opened = tokio::task::spawn_blocking(move || {
            Counter::open(std::path::Path::new(PROC), launcher)
        })
        .await
        .ok()
        .flatten()?;
        let counter = Arc::new(Mutex::new(opened));
        let mut table = self.lock();
        let refusals = table.running.get_mut(&key)?.refusals.as_mut()?;
        Some(Arc::clone(refusals.counter.get_or_insert(counter)))
    }

    /// The start answer of the job `key`, which began a moment ago: waits up to `wait`
    /// (at most [`START_WAIT`]) on efrd's clock, less when the job ends before, and
    /// reads what the sandbox refused it in that time. When the job runs on, efrd
    /// found its counter and the answer tells no refused send, the follower of its
    /// refused sends starts ([`follows`]).
    pub(crate) async fn start_answer(&self, key: JobKey, wait: Duration) -> StartAnswer {
        let wait = wait.min(START_WAIT);
        let clock = Arc::clone(&self.inner.clock);
        let start = clock.now();
        let running = self.lock().running.get(&key).map(|entry| {
            let proxied = entry.refusals.as_ref().is_some_and(|refusals| refusals.proxied);
            (entry.ended.clone(), entry.refusals.is_some(), proxied)
        });
        // NOTE: a job that ended before this look left the table; its record has the end.
        let Some((mut ended, counted, proxied)) = running else {
            let ended = self.find(key).await.ok().flatten();
            return StartAnswer { ended, ..StartAnswer::default() };
        };
        let mut counter = None;
        loop {
            if counted && counter.is_none() {
                counter = self.counter(key).await;
            }
            if ended.borrow().is_some() {
                break;
            }
            let passed = Duration::try_from(clock.now().duration_since(start)).unwrap_or_default();
            if passed >= wait {
                break;
            }
            tokio::select! {
                changed = ended.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                () = clock.sleep((wait - passed).min(START_POLL)) => {}
            }
        }
        let no_route = match &counter {
            Some(counter) => read(counter).await.unwrap_or(0),
            None => 0,
        };
        let finished = ended.borrow().as_ref().map(|(info, _)| info.clone());
        let mut blocked = Vec::new();
        {
            let mut table = self.lock();
            if let Some(entry) = table.running.get_mut(&key) {
                if let Some(proxy) = &entry.proxy {
                    blocked = hosts(&proxy.blocked_so_far().0);
                }
                if let Some(refusals) = entry.refusals.as_mut() {
                    refusals.told = refusals.told.max(no_route);
                }
            }
        }
        if follows(finished.is_some(), no_route)
            && let Some(counter) = counter
        {
            tokio::spawn(self.clone().follow_refusals(key, counter));
        }
        StartAnswer { ended: finished, facts: JobStartFacts::new(no_route, blocked), proxied }
    }

    /// The facts of the running job `key` for a watch notice: the count of its refused
    /// sends, and the note of what the proxy refused so far and of those sends; the
    /// count counts as told.
    pub(crate) async fn watch_facts(&self, key: JobKey) -> (u32, Option<String>) {
        let no_route = match self.counter(key).await {
            Some(counter) => read(&counter).await.unwrap_or(0),
            None => 0,
        };
        let mut table = self.lock();
        let Some(entry) = table.running.get_mut(&key) else { return (no_route, None) };
        let proxy = entry.proxy.as_ref().and_then(|proxy| {
            let (blocked, more) = proxy.blocked_so_far();
            blocked_note(&blocked, more, proxy.max_upload_bytes())
        });
        let refused = entry.refusals.as_mut().and_then(|refusals| {
            refusals.told = refusals.told.max(no_route);
            job_no_route_note(no_route, refusals.proxied)
        });
        (no_route, super::joined_notes(proxy, refused))
    }

    /// Reads the count of the running job `key` every [`REFUSAL_POLL`] until it passes
    /// what the model was told, then records `job_refused` and hands the actor the one
    /// notice of its own. Ends with the job and at efrd's stop.
    async fn follow_refusals(self, key: JobKey, counter: Arc<Mutex<Counter>>) {
        let clock = Arc::clone(&self.inner.clock);
        let stop = self.inner.cancel.clone();
        let Some(mut ended) = self.lock().running.get(&key).map(|entry| entry.ended.clone()) else {
            return;
        };
        loop {
            tokio::select! {
                () = stop.cancelled() => return,
                _ = ended.changed() => return,
                () = clock.sleep(REFUSAL_POLL) => {}
            }
            let Some(count) = read(&counter).await else { continue };
            let fire = {
                let mut table = self.lock();
                let Some(entry) = table.running.get_mut(&key) else { return };
                let info = entry.info.clone();
                let Some(refusals) = entry.refusals.as_mut() else { return };
                if refusals.noticed {
                    return;
                }
                (count > refusals.told).then(|| {
                    refusals.noticed = true;
                    refusals.told = count;
                    (info, refusals.proxied)
                })
            };
            if let Some((info, proxied)) = fire {
                self.refused(key, info, count, proxied).await;
                return;
            }
        }
    }

    /// Records `job_refused` for the job `info` with `count` refused sends, and hands
    /// the actor its notice.
    async fn refused(&self, key: JobKey, info: JobInfo, count: u32, proxied: bool) {
        let after = self.inner.clock.now().duration_since(info.started_at);
        let after_secs = u64::try_from(after.as_secs()).unwrap_or(0);
        let event = Event::JobRefused { job_id: info.id.clone(), after_secs, no_route: count };
        let facts = JobFacts::of(&event);
        let committed = self.inner.writer.append(Batch::new().event(key.conversation, event)).await;
        let seq = match committed {
            Ok(committed) => last_seq(&committed),
            Err(error) => {
                tracing::warn!(%error, job = %info.id, "a refused send of a job could not be recorded");
                return;
            }
        };
        let note = job_refused_text(info.id.as_str(), after_secs, count, proxied);
        let shown = info.output.display().to_string();
        let text = notice_text(&info, &shown, NoticeBody::Refused { note: &note });
        tracing::info!(conversation = %key.conversation, job = %info.id, count, "the sandbox refused a running job a send");
        let input = JobNoticeInput::new(info, NoticeKind::Refused, seq, text, true);
        self.notify(key.conversation, input.with_facts(facts));
    }
}

#[cfg(test)]
mod tests;
