//! The health round of a run: every open target is asked in turn, and a change is one DOWN or UP line. A target whose
//! kind gives a `probeEvery` is asked on a timer of its own, apart from the round.

use std::sync::Arc;
use std::time::Duration;

use ksp_agent::tools::{hold_tunnel, target_state};
use ksp_base::Env;
use ksp_base::traits::{CheckCtx, Kind, ProbeEvery};
use serde_json::Value;
use tokio::sync::watch;

use super::output::lock;
use super::state::{Health, HealthTask, Run, SlotState, TUNNEL_GONE, caught, down_entry, entry};

// The time a probe may take; Node gives none.
const PROBE_LIMIT: Duration = Duration::from_secs(30);

impl Run {
    /// One item for each open slot, then a round every `every`, and the timers of the slots that have one.
    pub fn start_health(self: &Arc<Self>, every: Duration, env: Env) {
        let count = lock(&self.slots).len();
        for at in 0..count {
            let found = lock(&self.slots).get(at).and_then(|slot| {
                let (opened, _) = slot.entry.as_ref().filter(|_| slot.state == SlotState::Open)?;
                Some((slot.kind.clone(), opened.clone()))
            });
            // The kind is asked with no lock held.
            let Some((kind, opened)) = found else {
                continue;
            };
            let asked = kind.probe_every(&opened);
            if let Some(slot) = lock(&self.slots).get_mut(at) {
                Run::health_item(slot, asked);
            }
        }
        // From now on a reconnect starts the timer of its new entry itself.
        let _ = self.probing.set(env.clone());
        for at in 0..count {
            self.start_probe(at);
        }
        let (stop, mut stopped) = watch::channel(false);
        let (busy, is_busy) = watch::channel(false);
        let run = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    biased;
                    _ = stopped.wait_for(|stopped| *stopped) => return,
                    _ = ticks.tick() => {}
                }
                let Some(run) = run.upgrade() else {
                    return;
                };
                if run.is_stopping() {
                    continue;
                }
                busy.send_replace(true);
                // A round that fails inside is not the last one.
                let _ = caught(Box::pin(run.check_once(&env))).await;
                busy.send_replace(false);
            }
        });
        *lock(&self.health) = Some(HealthTask {
            stop,
            busy: is_busy,
            task,
        });
    }

    /// The timer of one slot, so that a check that takes long holds up no other target. It skips a turn while its check
    /// runs, and ends with the item of the entry.
    pub fn start_probe(self: &Arc<Self>, at: usize) {
        let Some(env) = self.probing.get().cloned() else {
            return;
        };
        if self.is_stopping() {
            return;
        }
        let item = lock(&self.slots)
            .get(at)
            .filter(|slot| slot.state == SlotState::Open)
            .and_then(|slot| slot.item.clone());
        let Some(item) = item else {
            return;
        };
        let ProbeEvery::Seconds(seconds) = item.every else {
            return;
        };
        let every = self
            .limits
            .ping_second
            .saturating_mul(u32::try_from(seconds).unwrap_or(u32::MAX))
            .max(Duration::from_millis(1));
        let run = Arc::downgrade(self);
        let mut ended = item.cut.subscribe();
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    _ = ended.wait_for(|ended| *ended) => return,
                    _ = ticks.tick() => {}
                }
                let Some(run) = run.upgrade() else {
                    return;
                };
                if run.is_stopping() {
                    continue;
                }
                // A check that fails inside is not the last one.
                let _ = caught(Box::pin(run.check_slot(at, &env))).await;
            }
        });
        let mut probes = lock(&self.probes);
        probes.retain(|task| !task.is_finished());
        probes.push(task);
    }

    /// Ends every timer and every probe that runs, and waits at most `limit` for them.
    pub async fn end_probes(&self, limit: Duration) {
        for item in lock(&self.slots).iter().filter_map(|slot| slot.item.as_ref()) {
            item.cut.send_replace(true);
        }
        let tasks = std::mem::take(&mut *lock(&self.probes));
        let until = tokio::time::Instant::now() + limit;
        for mut task in tasks {
            if tokio::time::timeout_at(until, &mut task).await.is_err() {
                // Dropped, a probe that runs ends its program.
                task.abort();
            }
        }
    }

    // A target with a tunnel asks its shared connection first: while that check fails the target is down and its kind
    // is not asked. Then the probe of the kind, else the state of the record. A kind with `probeEvery` that gives none
    // for this target has nothing to probe.
    async fn state_now(&self, kind: &Arc<dyn Kind>, item: &Health, env: &Env) -> Option<String> {
        if let Some(tunnel) = &item.tunnel
            && tunnel.check().await
        {
            return Some(TUNNEL_GONE.to_owned());
        }
        let probed = if item.every == ProbeEvery::Never {
            None
        } else {
            let held = hold_tunnel(Some(&item.opened));
            let ctx = CheckCtx {
                env,
                secrets: &item.secrets,
                time_limit: PROBE_LIMIT,
                stop: item.cut.subscribe(),
                opened: &item.opened,
                extra_ca_bundle: None,
            };
            let probed = kind.probe(&item.record, ctx).await;
            drop(held);
            probed
        };
        if probed.is_some() {
            return probed;
        }
        let record = Value::Object(item.record.clone());
        let state = target_state(&self.all_kinds(), &record, env).await;
        Some(state.as_ref().and_then(Value::as_str).unwrap_or_default().to_owned())
    }

    // Each round walks the slots in selection order, but not those with a timer of their own.
    async fn check_once(&self, env: &Env) {
        let count = lock(&self.slots).len();
        for at in 0..count {
            if self.is_stopping() {
                return;
            }
            let timed = lock(&self.slots)
                .get(at)
                .and_then(|slot| slot.item.as_ref())
                .is_some_and(|item| matches!(item.every, ProbeEvery::Seconds(_)));
            if !timed {
                self.check_slot(at, env).await;
            }
        }
        if let Some(owners) = self.owners.get() {
            owners.check().await;
        }
    }

    // A slot that is not open, and a refused one, is passed over, before its check and after it. A reconnect that began
    // while the slot was checked changed its generation: that result is of the old entry and is dropped.
    async fn check_slot(&self, at: usize, env: &Env) {
        let item = {
            let slots = lock(&self.slots);
            let Some(slot) = slots.get(at).filter(|slot| slot.state == SlotState::Open) else {
                return;
            };
            slot.item
                .as_ref()
                .filter(|item| !item.refused)
                .map(|item| (slot.kind.clone(), item.clone(), slot.generation, slot.name().to_owned()))
        };
        let Some((kind, item, generation, name)) = item else {
            return;
        };
        let Some(state) = self.state_now(&kind, &item, env).await else {
            return;
        };
        if self.is_stopping() {
            return;
        }
        let up = state == "up";
        if item.up == up {
            return;
        }
        // The line is made before the lock: the text of a tunnel and that of a kind can come back to the run.
        let label = kind.names().label;
        let line = if up {
            let text = kind.up_message(&item.opened);
            entry(
                "target_recovered",
                label,
                &name,
                text.as_deref().unwrap_or_else(|| kind.back_message()),
            )
        } else {
            let text = match &item.tunnel {
                Some(tunnel) if state == TUNNEL_GONE => tunnel.gone(&name),
                _ => kind.down_message(&item.record, &state, &item.opened),
            };
            down_entry(label, &name, &text)
        };
        {
            let mut slots = lock(&self.slots);
            let Some(slot) = slots.get_mut(at).filter(|slot| slot.generation == generation) else {
                return;
            };
            let Some(now) = slot.item.as_mut().filter(|item| !item.refused && item.up != up) else {
                return;
            };
            now.up = up;
        }
        self.out.lifecycle(line);
    }
}
