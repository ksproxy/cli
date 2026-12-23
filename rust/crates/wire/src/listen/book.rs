//! What the listener keeps of each client address, in memory: its record, its wrong tokens of the last minute, its
//! block, its refused events and its open connections.

use super::{Event, Limits, PROGRAMS_MAX, UNKNOWN_CLIENT};
use ksp_base::time;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The refused events of one tick of the report timer name at most this many addresses; one more event is for the rest.
/// The first wrong tokens reported at once between two ticks count toward the same number, so the events of a window
/// stay few however many addresses send one.
const REFUSED_PER_TICK: usize = 10;

struct Record {
    from: String,
    client: String,
    // User-Agent and the last name given with it, the oldest first: the programs of one address differ in it.
    names: Vec<(String, String)>,
    first_seen: i64,
    last_call: Option<i64>,
    calls: u64,
    projects: Vec<String>,
    wrong: u64,
    // The times of the wrong tokens that count toward a block.
    recent: Vec<i64>,
    blocked_until: i64,
    // None: nothing waits for the report timer; a number: the wrong tokens that it will report.
    unreported: Option<u64>,
    announced: bool,
}

/// The records in the order in which their addresses were first seen.
pub(super) struct Book {
    wrong_max: usize,
    wrong_window: i64,
    block: i64,
    max_clients: usize,
    records: Vec<Record>,
    open: HashMap<String, usize>,
    // The first wrong tokens reported at once since the last tick.
    reported_now: usize,
}

fn millis(time: std::time::Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

impl Book {
    pub(super) fn new(limits: &Limits) -> Book {
        Book {
            wrong_max: limits.wrong_max,
            wrong_window: millis(limits.wrong_window),
            block: millis(limits.block),
            max_clients: limits.max_clients,
            records: Vec::new(),
            open: HashMap::new(),
            reported_now: 0,
        }
    }

    // The record that makes room: the one seen first that is neither blocked nor connected, else the one seen first
    // that is not connected, else the one seen first. So a block is not lost to new addresses.
    fn dropped_at(&self, now: i64) -> usize {
        let idle = |record: &Record| !self.open.contains_key(&record.from);
        let first = |wanted: &dyn Fn(&Record) -> bool| self.records.iter().position(wanted);
        first(&|record| idle(record) && record.blocked_until <= now)
            .or_else(|| first(&idle))
            .unwrap_or_default()
    }

    // The record of an address, made on first need.
    fn record(&mut self, from: &str, now: i64) -> &mut Record {
        let at = self.records.iter().position(|record| record.from == from);
        let at = at.unwrap_or_else(|| {
            if self.records.len() >= self.max_clients && !self.records.is_empty() {
                let dropped = self.dropped_at(now);
                self.records.remove(dropped);
            }
            self.records.push(Record {
                from: from.into(),
                client: UNKNOWN_CLIENT.into(),
                names: Vec::new(),
                first_seen: now,
                last_call: None,
                calls: 0,
                projects: Vec::new(),
                wrong: 0,
                recent: Vec::new(),
                blocked_until: 0,
                unreported: None,
                announced: false,
            });
            self.records.len() - 1
        });
        #[allow(clippy::indexing_slicing)] // the place was found or made above
        &mut self.records[at]
    }

    pub(super) fn opened(&mut self, from: &str) {
        *self.open.entry(from.into()).or_default() += 1;
    }

    pub(super) fn closed(&mut self, from: &str) {
        match self.open_of(from) {
            0 | 1 => self.open.remove(from),
            open => self.open.insert(from.into(), open - 1),
        };
    }

    /// The open connections of an address.
    pub(super) fn open_of(&self, from: &str) -> usize {
        self.open.get(from).copied().unwrap_or_default()
    }

    /// All open connections.
    pub(super) fn open(&self) -> usize {
        self.open.values().sum()
    }

    /// The time left of the block of an address, 0 when it is not blocked.
    pub(super) fn blocked_ms(&self, from: &str, now: i64) -> i64 {
        let record = self.records.iter().find(|record| record.from == from);
        record.map_or(0, |record| (record.blocked_until - now).max(0))
    }

    /// One wrong token. The first one of an address that has nothing waiting gives its event at once, while fewer than
    /// `REFUSED_PER_TICK` did since the last tick; any other one waits for the timer.
    pub(super) fn wrong(&mut self, from: &str, now: i64) -> Option<Event> {
        let (window, most, block) = (self.wrong_window, self.wrong_max, self.block);
        let may_report = self.reported_now < REFUSED_PER_TICK;
        let record = self.record(from, now);
        record.wrong += 1;
        record.recent.retain(|time| now - time < window);
        record.recent.push(now);
        if record.recent.len() >= most {
            record.blocked_until = now + block;
            record.recent.clear();
        }
        if record.unreported.is_none() && may_report {
            record.unreported = Some(0);
            self.reported_now += 1;
            return Some(Event::Refused {
                from: from.into(),
                count: 1,
            });
        }
        *record.unreported.get_or_insert_default() += 1;
        None
    }

    /// One tick of the report timer, which starts a new window: an event for each address with wrong tokens that are
    /// not reported yet, then one for all other addresses. An address reported now still waits, for the next tick; one
    /// with nothing new since the last tick has nothing waiting any more.
    pub(super) fn report(&mut self) -> Vec<Event> {
        self.reported_now = 0;
        let mut due = Vec::new();
        let (mut others, mut sum) = (0, 0);
        for record in &mut self.records {
            match record.unreported {
                Some(0) => record.unreported = None,
                Some(count) => {
                    record.unreported = Some(0);
                    if due.len() < REFUSED_PER_TICK {
                        due.push(Event::Refused {
                            from: record.from.clone(),
                            count,
                        });
                    } else {
                        others += 1;
                        sum += count;
                    }
                }
                None => {}
            }
        }
        if others > 0 {
            let addresses = if others == 1 { "address" } else { "addresses" };
            due.push(Event::Refused {
                from: format!("{others} other {addresses}"),
                count: sum,
            });
        }
        due
    }

    /// The client name of a message, whose program is its User-Agent. A message without a name gets the last one that
    /// came with this program, else the program itself.
    pub(super) fn named(&mut self, from: &str, client: &str, program: &str, now: i64) {
        let record = self.record(from, now);
        let known = record.names.iter().position(|(name, _)| name == program);
        if client != UNKNOWN_CLIENT {
            // The one that was named now is the newest.
            if let Some(at) = known {
                record.names.remove(at);
            }
            if record.names.len() >= PROGRAMS_MAX {
                record.names.remove(0);
            }
            record.names.push((program.into(), client.into()));
        }
        let name = record.names.iter().find(|(name, _)| name == program);
        record.client = name.map_or_else(|| program.into(), |(_, client)| client.clone());
    }

    /// One message handed on: counted, with its project. Gives the name of the client for the origin of the call, and
    /// the event of the first message of an address.
    pub(super) fn called(&mut self, from: &str, project: &str, now: i64) -> (String, Option<Event>) {
        let record = self.record(from, now);
        record.calls += 1;
        record.last_call = Some(now);
        if !record.projects.iter().any(|known| known == project) {
            record.projects.push(project.into());
        }
        let first = !std::mem::replace(&mut record.announced, true);
        let event = first.then(|| Event::Connected {
            from: from.into(),
            client: record.client.clone(),
            project: project.into(),
        });
        (record.client.clone(), event)
    }

    /// The records as listen.json has them.
    pub(super) fn list(&self) -> Vec<Value> {
        let shown = |record: &Record| {
            json!({
                "from": record.from,
                "client": record.client,
                "firstSeen": time::iso_string(record.first_seen),
                "lastCall": record.last_call.map(time::iso_string),
                "calls": record.calls,
                "projects": record.projects,
                "open": self.open_of(&record.from),
                "wrong": record.wrong,
            })
        };
        self.records.iter().map(shown).collect()
    }
}
