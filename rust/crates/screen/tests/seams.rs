//! That `Screen` is what `start` and the command line take. It is compiled and never run: the bodies are not there yet.

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::Kinds;
use ksp_screen::{Screen, ScreenOptions};
use ksp_start::input::Input;
use ksp_start::io::Io;
use ksp_start::screen_host::ScreenHost;
use ksp_start::signals::ProcessSignals;
use ksp_start::start::Host;

fn a_command(kinds: Arc<Kinds>, env: Env, signals: ProcessSignals) {
    let (io, input) = (Io::own(), Input::own());
    let screen = Arc::new(Screen::new(ScreenOptions {
        io: io.clone(),
        env,
        input: input.clone(),
        signals: signals.clone(),
        label: "default".to_owned(),
        several: false,
        serves: "--all".to_owned(),
        verbose: false,
        kinds: kinds.clone(),
    }));
    let mut host = Host::new(kinds, io, input, signals);
    host.rows = Some(screen.rows());
    host.terminal = Some(screen.terminal());
    let as_host: Arc<dyn ScreenHost> = screen.clone();
    host.screen = Some(as_host);
    let say = screen.clone();
    ksp_ssh::route_master_stderr(Some(Arc::new(move |line: &str| say.say(line))));
}

#[test]
fn the_screen_fits_start() {
    let _ = a_command;
}
