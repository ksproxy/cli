//! The health round of a run: every open target is asked in turn, and a change is one DOWN or UP line.

use std::sync::Arc;
use std::time::Duration;

use ksp_agent::tools::{hold_tunnel, target_state};
use ksp_base::Env;
use ksp_base::traits::{CheckCtx, Kind};
use serde_json::Value;
use tokio::sync::watch;

use super::output::lock;
use super::state::{Health, HealthTask, Run, SlotState, TUNNEL_GONE, caught, down_entry, entry};

// The time a probe may take; Node gives none.
const PROBE_LIMIT: Duration = Duration::from_secs(30);

impl Run {
    /// One item for each open slot, then a round every `every`.
    pub fn start_health(self: &Arc<Self>, every: Duration, env: Env) {
        for slot in lock(&self.slots)
            .iter_mut()
            .filter(|slot| slot.state == SlotState::Open)
        {
            Run::health_item(slot);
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

    // A target with a tunnel asks its shared connection first: while that check fails the target is down and its kind
    // is not asked. Then the probe of the kind, else the state of the record.
    async fn state_now(&self, kind: &Arc<dyn Kind>, item: &Health, env: &Env) -> Option<String> {
        if let Some(tunnel) = &item.tunnel
            && tunnel.check().await
        {
            return Some(TUNNEL_GONE.to_owned());
        }
        let held = hold_tunnel(Some(&item.opened));
        let probed = {
            let (_stop, stop) = watch::channel(false);
            let ctx = CheckCtx {
                env,
                secrets: &item.secrets,
                time_limit: PROBE_LIMIT,
                stop,
                opened: &item.opened,
                extra_ca_bundle: None,
            };
            kind.probe(&item.record, ctx).await
        };
        drop(held);
        if probed.is_some() {
            return probed;
        }
        let record = Value::Object(item.record.clone());
        let state = target_state(&self.kinds, &record, env).await;
        Some(state.as_ref().and_then(Value::as_str).unwrap_or_default().to_owned())
    }

    // Each round walks the slots in selection order. A slot that is not open, and a refused one, is passed over, before
    // its check and after it. A reconnect that began while a slot was checked changed its generation: that result is of
    // the old entry and is dropped.
    async fn check_once(&self, env: &Env) {
        let count = lock(&self.slots).len();
        for at in 0..count {
            if self.is_stopping() {
                return;
            }
            let item = {
                let slots = lock(&self.slots);
                let Some(slot) = slots.get(at).filter(|slot| slot.state == SlotState::Open) else {
                    continue;
                };
                slot.item
                    .as_ref()
                    .filter(|item| !item.refused)
                    .map(|item| (slot.kind.clone(), item.clone(), slot.generation, slot.name().to_owned()))
            };
            let Some((kind, item, generation, name)) = item else {
                continue;
            };
            let Some(state) = self.state_now(&kind, &item, env).await else {
                continue;
            };
            if self.is_stopping() {
                return;
            }
            let up = state == "up";
            if item.up == up {
                continue;
            }
            // The line is made before the lock: the text of a tunnel and that of a kind can come back to the run.
            let label = kind.names().label;
            let line = if up {
                entry("target_recovered", label, &name, kind.back_message())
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
                    continue;
                };
                let Some(now) = slot.item.as_mut().filter(|item| !item.refused && item.up != up) else {
                    continue;
                };
                now.up = up;
            }
            self.out.lifecycle(line);
        }
        if let Some(owners) = self.owners.get() {
            owners.check().await;
        }
    }
}
