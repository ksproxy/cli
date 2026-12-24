//! The one reader of standard input (`ksp_start::input`).

mod support;

use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ksp_base::traits::Typed;
use ksp_inventory::select::{Chunks, Item, line_checkbox};
use ksp_start::input::{Input, Interrupt};
use support::{kept, pipe, read_some, readable, terminal, type_into};

fn no_interrupt() -> Interrupt {
    Arc::new(|| {})
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_give_the_pieces_and_then_the_end() {
    let (read, mut write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    assert!(!input.is_tty());
    let mut keys = input.keys().expect("keys");
    type_into(&mut write, "ab");
    assert_eq!(&*keys.next().await.expect("a piece"), b"ab");
    drop(write);
    assert!(keys.next().await.expect("the end").is_empty());
    // The end stays the end.
    assert!(keys.next().await.expect("the end").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_read_while_no_reader_asks() {
    let (read, mut write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    type_into(&mut write, "before");
    let mut keys = input.keys().expect("keys");
    assert!(keys.end().is_empty(), "a pipe is not emptied at the end");
    drop(keys);
    let keys = input.keys().expect("keys");
    drop(keys);
    type_into(&mut write, " after");
    assert_eq!(
        read_some(&read),
        b"before after",
        "it is still there for another program"
    );
}

// A dropped `next` asks once: the piece is not lost and not read twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_wait_loses_nothing() {
    let (read, mut write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    let mut keys = input.keys().expect("keys");
    tokio::select! {
        biased;
        _ = keys.next() => panic!("nothing was typed"),
        () = std::future::ready(()) => {}
    }
    type_into(&mut write, "one");
    assert_eq!(&*keys.next().await.expect("a piece"), b"one");
    type_into(&mut write, "two");
    assert_eq!(&*keys.next().await.expect("a piece"), b"two");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_error_is_an_error() {
    let folder = std::fs::File::open(".").expect("a folder");
    let input = Input::from_fd(folder.as_raw_fd());
    let mut keys = input.keys().expect("keys");
    assert!(keys.next().await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_reader_takes_what_was_typed_from_the_terminal() {
    let (mut screen, side, _quiet) = terminal();
    let input = Input::from_fd(side.as_raw_fd());
    assert!(input.is_tty());
    let mut keys = input.keys().expect("keys");
    type_into(&mut screen, "typed ahead\n");
    assert!(readable(side.as_raw_fd(), 60_000));
    let left: Vec<u8> = keys.end().iter().flat_map(|piece| piece.to_vec()).collect();
    assert_eq!(left, b"typed ahead\n");
    assert!(!readable(side.as_raw_fd(), 0), "none is left for the shell");
    assert!(keys.end().is_empty(), "a second end is none");
}

#[test]
fn the_console_writes_on_stderr_and_passes_the_interrupt_on() {
    let (read, _write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    let (io, out, err) = kept();
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let console = input.console(
        &io,
        Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }),
    );
    assert!(!console.is_terminal());
    assert!(console.raw().is_err(), "a pipe has no raw mode");
    console.write("Passphrase: ");
    console.interrupt();
    assert_eq!((out.text().as_str(), err.text().as_str()), ("", "Passphrase: "));
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

// Raw mode is one for the whole process, so this is the one test that sets it.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_on_a_terminal() {
    let (mut screen, side, _quiet) = terminal();
    let input = Input::from_fd(side.as_raw_fd());
    let (io, _out, err) = kept();
    let owner = input.terminal(&io, no_interrupt());
    assert!(owner.can_ask());
    let types = async {
        let started = std::time::Instant::now();
        while !err.text().contains("name: ") {
            assert!(started.elapsed().as_secs() < 60, "no prompt");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        type_into(&mut screen, "web1\r");
    };
    let ask = async { owner.exclusive(false).await.ask("name: ", None).await };
    let (answer, ()) = tokio::join!(ask, types);
    assert!(matches!(answer, Typed::Text(text) if text == "web1"));
    assert_eq!(err.text(), "name: \n");
}

fn one_item() -> Vec<Item> {
    vec![Item {
        label: "web1".to_owned(),
        hint: None,
    }]
}

async fn picks(chunks: &mut Chunks) -> Option<Vec<usize>> {
    line_checkbox("Which ssh targets?", &one_item(), chunks, &mut Vec::new())
        .await
        .expect("picked")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picker_reads_through_the_input_and_leaves_the_rest() {
    let (read, mut write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    type_into(&mut write, "1\n");
    assert_eq!(picks(&mut input.chunks()).await, Some(vec![0]));
    type_into(&mut write, "all\n");
    assert_eq!(picks(&mut input.chunks()).await, Some(vec![0]));
    drop(write);
    assert_eq!(picks(&mut input.chunks()).await, None, "the end of the input");
}

// A piece that was read for a picker that never took it is the next reader's.
#[tokio::test(flavor = "multi_thread")]
async fn a_piece_that_was_not_taken_goes_back() {
    let (read, mut write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    let mut chunks = input.chunks();
    {
        let items = one_item();
        let mut output = Vec::new();
        let asks = line_checkbox("Which ssh targets?", &items, &mut chunks, &mut output);
        tokio::select! {
            biased;
            _ = asks => panic!("nothing was typed"),
            () = std::future::ready(()) => {}
        }
    }
    type_into(&mut write, "kept\n");
    while readable(read.as_raw_fd(), 0) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    drop(chunks);
    let mut keys = input.keys().expect("keys");
    assert_eq!(&*keys.next().await.expect("a piece"), b"kept\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_typed_ahead_of_a_picker_is_the_next_readers() {
    let (mut screen, side, _quiet) = terminal();
    let input = Input::from_fd(side.as_raw_fd());
    let chunks = input.chunks();
    type_into(&mut screen, "ahead\n");
    assert!(readable(side.as_raw_fd(), 60_000));
    drop(chunks);
    assert!(!readable(side.as_raw_fd(), 0), "taken from the terminal");
    let mut keys = input.keys().expect("keys");
    assert_eq!(&*keys.next().await.expect("a piece"), b"ahead\n");
}

// The terminal of `start` leaves SIGTERM and SIGHUP to `start`, which stops it: else its question could end, and what
// asked could go on, before `start` had heard the signal. A signal is for the whole process: the case runs in its own.
#[tokio::test]
async fn the_console_of_start_leaves_a_sigterm_to_the_stop_of_start() {
    use tokio::signal::unix::{SignalKind, signal};
    const NAME: &str = "the_console_of_start_leaves_a_sigterm_to_the_stop_of_start";
    if std::env::var_os("KSP_TEST_TERM").is_none() {
        let mut env: ksp_base::Env = std::env::vars().collect();
        env.insert("KSP_TEST_TERM".into(), "1".into());
        let exe = std::env::current_exe().expect("this program");
        let ran = ksp_base::exec::command(exe.to_str().expect("UTF-8"), &env)
            .args(["--exact", NAME])
            .output()
            .expect("it runs");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "{:?}: {said}",
            ran.status
        );
        return;
    }
    let (read, _write) = pipe();
    let (io, ..) = kept();
    let input = Input::from_fd(read.as_raw_fd());
    let start = input.console_of_start(&io, no_interrupt());
    let other = input.console(&io, no_interrupt());
    let mut left = start.hung_up();
    let ends = other.hung_up();
    let mut heard = signal(SignalKind::terminate()).expect("listens");
    // SAFETY: the signal is to this process, which listens for it.
    unsafe { libc::raise(libc::SIGTERM) };
    heard.recv().await;
    // The console of another command ends its question by itself.
    ends.await;
    let mut at_once = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(left.as_mut().poll(&mut at_once).is_pending());
}

// A terminal that cannot be opened again by its name, as in a container without /dev: here the master side of a pair,
// which the reader reads as it is, blocking.
#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_that_cannot_be_opened_again_is_read_and_emptied_all_the_same() {
    let (screen, side, _quiet) = terminal();
    let mut side = std::fs::File::from(side);
    let input = Input::from_fd(screen.as_raw_fd());
    assert!(input.is_tty());
    let mut keys = input.keys().expect("keys");
    type_into(&mut side, "one");
    assert_eq!(&*keys.next().await.expect("a piece"), b"one");
    type_into(&mut side, "typed ahead");
    assert!(readable(screen.as_raw_fd(), 60_000));
    let left: Vec<u8> = keys.end().iter().flat_map(|piece| piece.to_vec()).collect();
    assert_eq!(left, b"typed ahead");
    assert!(!readable(screen.as_raw_fd(), 0), "none is left");
}
