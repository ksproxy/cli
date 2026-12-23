//! The page of `--view` (`openWebPage` of src/start.js), and what it hears from a run: where each secret came from,
//! never a value.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::traits::Stop;
use ksp_base::{Env, Object};
use ksp_secrets::secret_sources::Origin;
use ksp_web::process::{Page, PageEvent, open_page};
use serde_json::{Value, json};

use super::output::lock;
use super::state::Run;

impl Run {
    pub(super) fn tell_page(&self, line: &Value) {
        if let Some(page) = self.page.get() {
            page(line);
        }
    }

    /// Each line holds every name told so far, a later origin of a name replacing the earlier one.
    pub(super) fn tell_secrets(&self, origins: Vec<Origin>) {
        if self.page.get().is_none() {
            return;
        }
        let project = self.out.project.clone();
        let items: Vec<Value> = {
            let mut told = lock(&self.told_origins);
            for one in origins {
                let mut item = json!({ "name": one.name, "source": one.source });
                if let (Some(since), Some(fields)) = (one.since, item.as_object_mut()) {
                    fields.insert("since".into(), since.into());
                }
                told.insert(one.name, item);
            }
            told.values().cloned().collect()
        };
        self.tell_page(&json!({ "secrets": { "project": project, "items": items } }));
    }
}

/// `say` of `openWebPage`.
type Say = Arc<dyn Fn(&str) + Send + Sync>;
/// `onAddress`: the address of the page, and None once it ended by itself.
type OnAddress = Arc<dyn Fn(Option<&str>) + Send + Sync>;

/// The page is killed when a run drops it, and it passes on what it was told in a process of its own: after the word of a
/// stop it gets this long.
pub(crate) const LAST_WORD: Duration = Duration::from_millis(200);

/// What is left of that time `now`, for a page that was told at `told`.
pub(crate) fn left_of(told: Instant, now: Instant) -> Duration {
    LAST_WORD.saturating_sub(now.saturating_duration_since(told))
}

const WEB_ENDED: &str = "WARN the web page has ended";

fn web_failed(reason: &str) -> String {
    format!("WARN the web page could not start: {reason}")
}

fn web_line(address: &str) -> String {
    format!("Web page: {address}   (only on this machine, ends with this start)")
}

/// Opens the page once, for a start or for `start_many`: the line of its address, or the WARN of why it could not start.
/// A stop during the wait ends it, with no line. The last drop of the page closes it.
pub(crate) async fn open_web_page(
    env: &Env,
    say: Say,
    stopped: Arc<dyn Fn() -> bool + Send + Sync>,
    stop: Option<Stop>,
    on_line: Arc<dyn Fn(&Object) + Send + Sync>,
    on_address: OnAddress,
) -> Option<Arc<Page>> {
    let opened = open_page(env, stop.clone()).await;
    if stop.is_some_and(|stop| *stop.borrow()) {
        return None;
    }
    let (page, mut events) = match opened {
        Ok(opened) => opened,
        Err(reason) => {
            say(&web_failed(&reason));
            return None;
        }
    };
    say(&web_line(page.address()));
    on_address(Some(page.address()));
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            match event {
                PageEvent::Line(line) => on_line(&line),
                PageEvent::Ended => {
                    on_address(None);
                    if !stopped() {
                        say(WEB_ENDED);
                    }
                }
            }
        }
    });
    Some(Arc::new(page))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{LAST_WORD, left_of};

    // The time of the word counts from when the page was told, so that a stop that took longer does not wait again.
    #[test]
    fn what_is_left_of_the_time_of_the_last_word() {
        let told = Instant::now();
        assert_eq!(left_of(told, told), LAST_WORD);
        assert_eq!(
            left_of(told, told + Duration::from_millis(50)),
            LAST_WORD - Duration::from_millis(50)
        );
        assert_eq!(left_of(told, told + LAST_WORD * 3), Duration::ZERO);
    }
}
