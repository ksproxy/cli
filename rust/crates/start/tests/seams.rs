//! That the signatures of `ksp-start` fit each other and the parts below, as another part uses them. It is compiled and
//! never run: the bodies are not there yet.

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::{Kind, Kinds, Opened};
use ksp_secrets::terminal::Terminal;
use ksp_start::input::Input;
use ksp_start::io::Io;
use ksp_start::live::Rows;
use ksp_start::open::{CountEntries, OpenRequest, open_target};
use ksp_start::screen_host::{Registered, ScreenHost};
use ksp_start::signals::ProcessSignals;
use ksp_start::start::Host;
use ksp_wire::control::Message;

fn a_command(kinds: Arc<Kinds>, env: Env, signals: ProcessSignals) {
    let (io, input) = (Io::own(), Input::own());
    let terminal = input.terminal(&io, signals.interrupt());
    let _other = Terminal::with(input.console(&io, signals.interrupt()));
    let mut host = Host::new(kinds.clone(), io.clone(), input, signals.clone());
    host.rows = Some(Rows::new(&io, &env, &signals, None));
    host.terminal = Some(terminal);
    let _finder = ksp_web::rules_history::rule_lookup(kinds, &env);
}

// What `start` does with a project that the screen registered.
async fn a_screen(screen: &dyn ScreenHost, project: Registered) {
    let sent = Arc::new(|message: &Message| matches!(message, Message::Line(_)));
    let _done = (project.reconnect)("web1".to_owned(), sent).await;
    let _item = (project.item)("web1");
    screen.register(project);
}

// The UP line over the entries that `count_entries` gives.
async fn an_open<'a>(mut request: OpenRequest<'a>, count_entries: &'a CountEntries) {
    request.count_entries = Some(count_entries);
    let _result = open_target(request).await;
}

fn a_count(kind: &dyn Kind, opened: &Arc<Opened>, count_entries: &CountEntries) {
    let entries = count_entries(opened);
    let entries: Vec<&Opened> = entries.iter().map(Arc::as_ref).collect();
    let _text = kind.count(&Default::default(), opened, Some(&entries));
}

#[test]
fn the_signatures_fit_together() {
    let _ = (a_command, a_screen, an_open, a_count);
}
