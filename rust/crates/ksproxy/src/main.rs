//! The program `ksproxy` (src/entry.js, bin/ksproxy.js): which part of ksproxy this process is, and the runtime it runs
//! in. See "Wave 2" of rust/INTERFACES.md.

use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use ksp_base::http::proxy::stops_at_start;
use ksp_base::self_part::{Part, take_part};
use ksp_base::{Env, exec, started};

mod as_node;

/// How long the end of the runtime waits for what runs on a blocking thread.
const RUNTIME_END: Duration = Duration::from_millis(100);

/// The fewest threads of the runtime: `decide` runs in `block_in_place`, also on a machine with one processor.
const LEAST_WORKERS: usize = 4;

fn main() -> ExitCode {
    // First, before any thread, as Node does at its own start.
    exec::at_start();
    as_node::at_start();
    let code = guarded(|| {
        let mut env = Env::from_process();
        // Node ends on such an address before it runs any part of ksproxy.
        if let Some(why) = stops_at_start(&env) {
            complain(&why);
            return 1;
        }
        let args: Vec<String> = std::env::args_os()
            .skip(1)
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        match take_part(&mut env) {
            // No runtime here: the page locks the process before it makes a thread.
            Some(Part::Page) => ksp_web::page::run_page(env, ksp_kinds::all()),
            Some(Part::Askpass) => askpass(&args, &env),
            None => command_line(args, env),
        }
    });
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Where Node prints an error that nothing caught, with its stack, and ends with 1. The message of a panic can hold a
/// value: it is never printed. The terminal comes back by the drops of the unwinding (raw mode, the full screen).
fn guarded(run: impl FnOnce() -> i32) -> i32 {
    panic::set_hook(Box::new(|_| complain("internal error")));
    panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or(1)
}

/// A line on standard error. It never panics: a standard error that is closed must not abort the process.
fn complain(text: &str) {
    writeln!(std::io::stderr(), "ksproxy: {text}").ok();
}

/// The helper of the saved ssh passwords, which ssh runs.
fn askpass(args: &[String], env: &Env) -> i32 {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let Ok(runtime) = runtime else { return 1 };
    runtime.block_on(ksp_ssh::ssh_askpass::main(args, env, |text| {
        std::io::stdout().write_all(text.as_bytes()).ok();
    }))
}

fn command_line(args: Vec<String>, env: Env) -> i32 {
    // What this process starts is listed, and ended when the guard drops.
    let _list = match started::open_list(&env) {
        Ok(list) => list,
        Err(error) => {
            complain(&error);
            return 1;
        }
    };
    let processors = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(processors.max(LEAST_WORKERS))
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            complain(&error.to_string());
            return 1;
        }
    };
    let code = runtime.block_on(ksp_commands::run(args, env, Arc::new(ksp_kinds::all())));
    runtime.shutdown_timeout(RUNTIME_END);
    code
}

#[cfg(test)]
mod tests {
    use ksp_base::{Env, exec};

    use super::guarded;

    const HELPER: &str = "KSP_TEST_PANIC";

    // Run by the test below in a process of its own, whose standard error it reads. Alone it does nothing.
    #[test]
    fn helper_that_panics() {
        if std::env::var_os(HELPER).is_some() {
            assert_eq!(guarded(|| panic!("made-up-value")), 1);
        }
    }

    #[test]
    fn a_panic_that_nothing_catches_says_internal_error_and_no_value() {
        let mut env = Env::default();
        env.insert(HELPER.to_owned(), "1".to_owned());
        let itself = std::env::current_exe().unwrap();
        let out = exec::command(itself.to_str().unwrap(), &env)
            .args(["--exact", "tests::helper_that_panics", "--nocapture"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        let shown = String::from_utf8_lossy(&out.stdout);
        // Success: the code that the helper got is 1, the exit code of the program.
        assert!(out.status.success(), "{shown}{said}");
        assert_eq!(said, "ksproxy: internal error\n");
        assert!(!shown.contains("made-up-value"), "{shown}");
        assert!(shown.contains("1 passed"), "{shown}");
    }
}
