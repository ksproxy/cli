//! The end of a run, in one order (`cleanup` of src/start.js): a time is the most that a step is waited for.

use ksp_base::Env;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ksp_base::{paths, session, trust};
use serde_json::Value;

use ksp_kube::routes::Masters;

use super::output::lock;
use super::state::{Run, SlotState, entry};

pub(super) const SERVER_CLOSE: Duration = Duration::from_millis(2000);

/// `bounded`: waits for the work at most that long; one that takes longer runs on.
pub(super) async fn bounded(work: impl Future<Output = ()> + Send + 'static, limit: Duration) {
    tokio::time::timeout(limit, tokio::spawn(work)).await.ok();
}

impl Run {
    /// Once; a second call waits for the first. A panic of a step ends it, once: the run goes on to say its last lines,
    /// and `broke` says that it gives 1.
    pub async fn cleanup(self: &Arc<Self>) {
        let once = || async {
            if super::state::caught(Box::pin(self.clean_up())).await.is_err() {
                self.broke.store(true, Ordering::SeqCst);
            }
        };
        self.cleaned.get_or_init(once).await;
    }

    async fn clean_up(self: &Arc<Self>) {
        // Dropped last, also when a step before it panics.
        let _remains = Remains(self.folders.get().cloned());
        #[cfg(test)]
        assert!(
            !self.fail_clean_up.load(Ordering::SeqCst),
            "made to fail in the clean-up"
        );
        self.request_stop(None, true);
        // A run that ended before its summary: its own table ends without one; its part of a shared table is done, so
        // that no other project waits for it.
        if let Some(table) = self.out.table() {
            if self.ended.is_none() {
                table.close();
            } else {
                // Not awaited: the table does the rest, also the held part of a project that is left out.
                let out = self.out.clone();
                let write = move |text: &str| out.write(crate::live::Which::Stderr, text, true);
                drop(table.finish(self.out.project.as_deref(), &write));
            }
        }
        // The control socket before the other steps: no reconnect request is taken from now on.
        let control = lock(&self.control).take();
        if let Some(control) = control {
            bounded(async move { control.close().await }, SERVER_CLOSE).await;
        }
        // The health round: no new one. Every timer and probe is ended, and the running ones are waited for.
        let health = lock(&self.health).take();
        if let Some(health) = &health {
            health.stop.send_replace(true);
        }
        self.end_probes(self.limits.health_wait).await;
        if let Some(mut health) = health {
            let idle = health.busy.wait_for(|busy| !*busy);
            tokio::time::timeout(self.limits.health_wait, idle).await.ok();
        }
        // The call service takes no new call from here on. Its close also waits a little for the calls that run, and one
        // that waits for its review ends only with the review service below: so it is waited for after that, and only
        // then does the follower of the log read its last.
        let server = lock(&self.call_server).take();
        let calls = server.map(|server| tokio::spawn(bounded(async move { server.close().await }, SERVER_CLOSE)));
        // Every reconnect that runs: its open sees the stop, and it closes what it holds. Past the wait it writes nothing.
        let mut running = self.reconnects.subscribe();
        tokio::time::timeout(self.limits.reconnect_stop, running.wait_for(|count| *count == 0))
            .await
            .ok();
        self.quiet.store(true, Ordering::SeqCst);
        let review = lock(&self.review).take();
        if let Some(review) = review {
            bounded(async move { review.close().await }, SERVER_CLOSE).await;
        }
        // The calls that the stop cut have ended now and written their entries.
        if let Some(calls) = calls {
            calls.await.ok();
        }
        let follower = lock(&self.follower).take();
        if let Some(follower) = follower {
            // It reads the rest of the log on the thread it blocks.
            tokio::task::spawn_blocking(move || follower.stop(true)).await.ok();
        }
        // The proxies of the forwards first, so that no stream outlives the cluster it goes through; then each target's
        // kind, then its tunnel; then the shared connections, before the socket folder is emptied.
        if let Some(owners) = self.owners.get() {
            owners.close_all().await;
        }
        // Every proxy of the forwards is of a cluster that a route goes through. Without such a route there is none to
        // close, and nothing is waited for, as Node waits for nothing then: else the other sessions of start_many would
        // go on in the middle of the end of one that opened nothing.
        let proxies = self
            .facts
            .get()
            .is_some_and(|facts| facts.routes.iter().any(|(_, route)| route.contains_key("kubernetes")));
        if let Some(masters) = self.masters.get()
            && proxies
        {
            masters.close_forwards().await;
        }
        if let Some(facts) = self.facts.get() {
            let open: Vec<_> = lock(&self.slots)
                .iter_mut()
                .filter(|slot| slot.state == SlotState::Open)
                .filter_map(|slot| slot.opened.take())
                .collect();
            let closing: Vec<_> = open
                .into_iter()
                .map(|target| {
                    let env = facts.env.clone();
                    tokio::spawn(async move { target.close(&env).await })
                })
                .collect();
            for one in closing {
                // A close that panicked: the others go on, and the run gives 1.
                if one.await.is_err() {
                    self.broke.store(true, Ordering::SeqCst);
                }
            }
        }
        if let Some(masters) = self.masters.get() {
            match proxies {
                true => masters.close_all().await,
                false => masters.masters().close_all().await,
            }
        }
        // Whatever private file is still there, and nothing is written from now on.
        if let Some(files) = self.private_files.get() {
            files.close();
        }
        let askpass = lock(&self.askpass).take();
        if let Some(askpass) = askpass {
            askpass.close().await;
        }
        // A stop that was asked may still be on its way to the page, while a screen gives the terminal back: it has
        // told the page once it is heard here.
        let mut stopped = self.stopped();
        tokio::time::timeout(SERVER_CLOSE, stopped.wait_for(|stopped| *stopped))
            .await
            .ok();
        // The page of this run, when it was told of a stop; a project of start_many leaves the page to that one.
        let own = self.ended.is_none() && self.page.get().is_some();
        if let Some(told) = self.told_stop.get().copied().filter(|_| own) {
            tokio::time::sleep(super::page::left_of(told, std::time::Instant::now())).await;
        }
    }

    pub async fn finish_table(self: &Arc<Self>) {
        let Some(table) = self.out.table() else {
            return;
        };
        let out = self.out.clone();
        let write = move |text: &str| out.write(crate::live::Which::Stderr, text, true);
        table.finish(self.out.project.as_deref(), &write).await;
    }

    pub fn announce_closing(&self) {
        if self.closing_shown.swap(true, Ordering::SeqCst) {
            return;
        }
        // In start_many, several is shared and the screen is closed by it.
        if self.ended.is_none() {
            self.close_screen();
        }
        let mut closing = entry("session_closing", "", "", "");
        closing.shift_remove("kind");
        closing.shift_remove("target");
        let reason = lock(&self.reason).clone();
        closing.insert("message".into(), reason.map_or(Value::Null, Value::from));
        // A session of start_many that ends on its own stops the others before anyone can read that it ends.
        let others = match &self.ending {
            Some(ending) if !self.is_stopping() => ending(self.any_open()),
            _ => false,
        };
        self.out.lifecycle(closing);
        // As their stop, which ends the question that one of them waits at.
        if others {
            self.terminal.stop();
        }
    }

    pub fn announce_closed(&self) {
        if !self.closing_shown.load(Ordering::SeqCst) || self.closed_shown.swap(true, Ordering::SeqCst) {
            return;
        }
        let counts = *lock(&self.out.counts);
        let total = counts.ok + counts.failed + counts.denied;
        let mut ended = ksp_base::Object::new();
        ended.insert("event".into(), "session_end".into());
        ended.insert("ok".into(), counts.ok.into());
        ended.insert("failed".into(), counts.failed.into());
        ended.insert("denied".into(), counts.denied.into());
        let message = format!(
            "{total} calls: {} ok, {} failed, {} denied",
            counts.ok, counts.failed, counts.denied
        );
        ended.insert("message".into(), message.into());
        self.out.lifecycle(ended);
    }
}

/// `emptyDirectory`: removes every entry that it can; a folder that is not there is none.
pub(super) fn empty_directory(dir: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            std::fs::remove_dir_all(path).ok();
        } else {
            std::fs::remove_file(path).ok();
        }
    }
}

// The session file, the CA bundle and what is in the socket folder of a run that owns them: they go when this does.
struct Remains(Option<(String, Env)>);

impl Drop for Remains {
    fn drop(&mut self) {
        let Some((session_dir, env)) = &self.0 else {
            return;
        };
        session::clear_session(session_dir).ok();
        // clear_session removes session.json only: the bundle of the extra CAs goes here.
        trust::remove_bundle(session_dir);
        if let Ok(sockets) = paths::socket_dir(env) {
            empty_directory(&sockets);
        }
    }
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::{Remains, bounded, empty_directory};
    use ksp_base::{Env, paths};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn a_panic_in_the_clean_up_still_removes_the_session_file_and_the_sockets() {
        let folder = std::path::PathBuf::from(format!("/tmp/ksl-{}-remains", tmp_names::tag()));
        let at = |name: &str| format!("{}/{name}", folder.display());
        let env: Env = [("KSPROXY_STATE_DIR".to_owned(), at("s"))].into_iter().collect();
        let sockets = paths::socket_dir(&env).expect("sockets");
        for dir in [&sockets, &at("s/session")] {
            std::fs::create_dir_all(dir).expect("made");
        }
        std::fs::write(at("s/session/session.json"), "{}").expect("written");
        std::fs::write(format!("{sockets}/ssh-web1"), "").expect("written");
        let held = Some((at("s/session"), env.clone()));
        let done = std::panic::catch_unwind(move || {
            let _remains = Remains(held);
            panic!("made to fail");
        });
        assert!(done.is_err());
        assert!(!std::path::Path::new(&at("s/session/session.json")).exists());
        assert!(!std::path::Path::new(&format!("{sockets}/ssh-web1")).exists());
        std::fs::remove_dir_all(&folder).ok();
    }

    // test/start-units.test.js: bounded.
    #[tokio::test]
    async fn a_bounded_step_ends_with_its_work_or_at_the_limit_and_the_work_goes_on() {
        let began = Instant::now();
        bounded(async {}, Duration::from_secs(60)).await;
        bounded(async { panic!("made to fail") }, Duration::from_secs(60)).await;
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "it does not wait for the limit"
        );
        let done = Arc::new(AtomicBool::new(false));
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let said = done.clone();
        let began = Instant::now();
        let work = async move {
            wait.await.ok();
            said.store(true, Ordering::SeqCst);
        };
        let gave_up = tokio::time::timeout(Duration::from_secs(60), bounded(work, Duration::from_millis(100)));
        gave_up.await.expect("it gives up at the limit");
        assert!(began.elapsed() >= Duration::from_millis(100));
        assert!(!done.load(Ordering::SeqCst), "it gave up");
        go.send(()).expect("the work still waits");
        while !done.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    // test/start-units.test.js: emptyDirectory.
    #[test]
    fn a_folder_is_emptied_of_everything_and_a_missing_one_is_left() {
        let folder = std::path::PathBuf::from(format!("/tmp/ksl-{}-empty", tmp_names::tag()));
        std::fs::create_dir_all(folder.join("sub/deep")).expect("made");
        std::fs::write(folder.join("sub/deep/f"), "3").expect("written");
        std::fs::write(folder.join("drop"), "2").expect("written");
        // A link goes, what it leads to stays.
        let kept = folder.with_extension("kept");
        std::fs::create_dir_all(&kept).expect("made");
        std::fs::write(kept.join("there"), "1").expect("written");
        std::os::unix::fs::symlink(&kept, folder.join("link")).expect("a link");
        let at = folder.to_str().expect("UTF-8");
        empty_directory(at);
        assert_eq!(std::fs::read_dir(&folder).expect("the folder").count(), 0);
        assert!(kept.join("there").exists());
        empty_directory(&format!("{at}/missing"));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::remove_dir_all(&kept).ok();
    }
}
