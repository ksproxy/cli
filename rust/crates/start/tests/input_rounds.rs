//! The reader of a terminal beside another reader of the same one: no end of a question and no end of a reader waits
//! for a key that another one took. Each case runs `ROUNDS` times, since who gets a key is by chance.

mod support;

use std::io::Write;
use std::os::fd::{AsRawFd, RawFd};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ksp_secrets::terminal::Keys;
use ksp_start::input::Input;
use support::{pipe, terminal, type_into};

const ROUNDS: usize = 200;
/// Far longer than any step takes.
const LIMIT: Duration = Duration::from_secs(10);

/// Asks for a piece and gives the wait up: the reader is left asked.
async fn ask(keys: &mut Box<dyn Keys>) {
    tokio::select! {
        biased;
        _ = keys.next() => {}
        () = std::future::ready(()) => {}
    }
}

/// `end` of each, on a thread of its own, within the limit.
fn end(mut readers: Vec<Box<dyn Keys>>, what: &str) {
    let (done, over) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for keys in &mut readers {
            keys.end();
        }
        drop(readers);
        done.send(()).ok();
    });
    assert!(over.recv_timeout(LIMIT).is_ok(), "{what}: the end of a reader hangs");
}

/// Another program that reads the same descriptor, until it is told to go.
fn thief(fd: RawFd) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let over = Arc::new(AtomicBool::new(false));
    let told = over.clone();
    let thread = std::thread::spawn(move || {
        let mut piece = [0_u8; 64];
        while !told.load(Ordering::SeqCst) {
            let mut wait = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: poll reads and writes the one entry; read writes into the piece, of the length given.
            unsafe {
                if libc::poll(&raw mut wait, 1, 1) == 1 {
                    libc::read(fd, piece.as_mut_ptr().cast(), piece.len());
                }
            }
        }
    });
    (over, thread)
}

fn set_nonblocking(fd: RawFd) {
    // SAFETY: fcntl with these two commands takes and gives flags only.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        assert!(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_that_is_not_blocking_is_never_deaf_after_another_reader_took_a_key() {
    let (mut screen, side, _quiet) = terminal();
    set_nonblocking(side.as_raw_fd());
    let input = Input::from_fd(side.as_raw_fd());
    for round in 0..ROUNDS {
        let mut keys = input.keys().expect("keys");
        ask(&mut keys).await;
        let (over, other) = thief(side.as_raw_fd());
        type_into(&mut screen, "a\n");
        tokio::time::sleep(Duration::from_millis(3)).await;
        over.store(true, Ordering::SeqCst);
        other.join().expect("the other reader");
        type_into(&mut screen, "b\n");
        let got = tokio::time::timeout(LIMIT, keys.next()).await;
        let piece = got.unwrap_or_else(|_| panic!("round {round}: deaf")).expect("a piece");
        assert!(!piece.is_empty(), "round {round}");
        end(vec![keys], &format!("round {round}"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_readers_of_one_input_both_end() {
    let (mut screen, side, _quiet) = terminal();
    let input = Input::from_fd(side.as_raw_fd());
    for round in 0..ROUNDS {
        let mut one = input.keys().expect("keys");
        let mut two = input.keys().expect("keys");
        ask(&mut one).await;
        ask(&mut two).await;
        type_into(&mut screen, "x\n");
        let got = tokio::time::timeout(LIMIT, async {
            tokio::select! {
                piece = one.next() => piece,
                piece = two.next() => piece,
            }
        })
        .await;
        got.unwrap_or_else(|_| panic!("round {round}: deaf")).expect("a piece");
        end(vec![one, two], &format!("round {round}"));
    }
}

/// A child of a test, which goes also when the test fails.
struct Ended(std::process::Child);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_ends_beside_a_child_that_reads_the_terminal() {
    let (mut screen, side, _quiet) = terminal();
    let input = Input::from_fd(side.as_raw_fd());
    let _child = Ended(
        ksp_base::exec::command("cat", &ksp_base::Env::from_process())
            .stdin(Stdio::from(side.try_clone().expect("the terminal")))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("cat"),
    );
    for round in 0..ROUNDS {
        let mut keys = input.keys().expect("keys");
        ask(&mut keys).await;
        type_into(&mut screen, "x\n");
        tokio::time::sleep(Duration::from_millis(1)).await;
        end(vec![keys], &format!("round {round}"));
    }
}

/// A pipe cannot be opened once more, so here the wait for the thread of the reader has a limit.
#[tokio::test(flavor = "multi_thread")]
async fn a_reader_of_a_pipe_ends_beside_another_reader() {
    for round in 0..ROUNDS {
        let (read, mut write) = pipe();
        let input = Input::from_fd(read.as_raw_fd());
        let mut keys = input.keys().expect("keys");
        ask(&mut keys).await;
        let (over, other) = thief(read.as_raw_fd());
        write.write_all(b"a").expect("written");
        tokio::time::sleep(Duration::from_millis(1)).await;
        over.store(true, Ordering::SeqCst);
        end(vec![keys], &format!("round {round}"));
        // The other reader can stand in its read: the end of the pipe lets it go.
        drop(write);
        other.join().expect("the other reader");
    }
}
