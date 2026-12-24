// test/select.test.js and test/select-extra.test.js.

use super::*;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn initial(count: usize) -> State {
    State {
        count,
        ..State::default()
    }
}

fn at(cursor: usize) -> State {
    State { cursor, ..initial(3) }
}

#[test]
fn reduce_key_wraps_the_cursor() {
    assert_eq!(reduce_key(&at(2), "down").cursor, 0);
    assert_eq!(reduce_key(&at(0), "up").cursor, 2);
    assert_eq!(reduce_key(&at(0), "down").cursor, 1);
}

#[test]
fn reduce_key_space_toggles_and_keeps_the_list_sorted() {
    let mut state = reduce_key(&at(2), "space");
    assert_eq!(state.selected, [2]);
    state.cursor = 0;
    state = reduce_key(&state, "space");
    assert_eq!(state.selected, [0, 2]);
    assert_eq!(reduce_key(&state, "space").selected, [2]);
}

#[test]
fn reduce_key_a_selects_all_then_clears() {
    let all = reduce_key(&initial(3), "a");
    assert_eq!(all.selected, [0, 1, 2]);
    assert!(reduce_key(&all, "a").selected.is_empty());
    let one = State {
        selected: vec![1],
        ..initial(3)
    };
    assert_eq!(reduce_key(&one, "a").selected, [0, 1, 2]);
}

#[test]
fn reduce_key_enter_and_cancel() {
    assert!(reduce_key(&initial(3), "enter").done);
    assert!(reduce_key(&initial(3), "cancel").cancelled);
    assert!(!reduce_key(&initial(3), "enter").cancelled);
}

#[test]
fn reduce_key_with_an_empty_list_keeps_the_cursor_and_ignores_unknown_keys() {
    assert_eq!(reduce_key(&initial(0), "up").cursor, 0);
    assert_eq!(reduce_key(&initial(0), "down").cursor, 0);
    let state = State {
        cursor: 1,
        ..initial(3)
    };
    assert_eq!(reduce_key(&state, "unknown-key"), state);
}

#[test]
fn number_selection() {
    assert_eq!(parse_number_selection("1,3", 3).unwrap(), [0, 2]);
    assert_eq!(parse_number_selection("3 1 1", 3).unwrap(), [0, 2]);
    assert_eq!(parse_number_selection("all", 3).unwrap(), [0, 1, 2]);
    assert!(parse_number_selection("", 3).unwrap().is_empty());
    for bad in ["0", "4", "x", "1,x", "-1", "1.5", "99999999999999999999999"] {
        assert!(parse_number_selection(bad, 3).is_err(), "{bad}");
    }
    assert_eq!(parse_number_selection(" \u{feff}ALL\n", 2).unwrap(), [0, 1]);
    // White space as JavaScript takes it, not the space alone.
    assert_eq!(parse_number_selection("1\t3\u{a0}2", 3).unwrap(), [0, 1, 2]);
}

fn items() -> Vec<Item> {
    [("alpha", Some("first")), ("beta", None), ("gamma", Some("third"))]
        .into_iter()
        .map(|(label, hint)| Item {
            label: label.into(),
            hint: hint.map(Into::into),
        })
        .collect()
}

fn chunks(pieces: &[&[u8]]) -> Chunks {
    let (send, receive) = mpsc::channel(pieces.len() + 1);
    for piece in pieces {
        send.try_send(Ok(piece.to_vec())).unwrap();
    }
    receive.into()
}

// A terminal that counts how often raw mode was set and taken back.
#[derive(Default)]
struct Fake {
    columns: Option<usize>,
    set: Arc<AtomicUsize>,
    taken_back: Arc<AtomicUsize>,
    refuses: bool,
}

struct Back(Arc<AtomicUsize>);

impl Drop for Back {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl Screen for Fake {
    fn columns(&self) -> Option<usize> {
        self.columns
    }
    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        if self.refuses {
            return Err(io::Error::other("no terminal"));
        }
        self.set.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Back(self.taken_back.clone())))
    }
}

impl Fake {
    fn restored(&self) -> bool {
        self.set.load(Ordering::SeqCst) == 1 && self.taken_back.load(Ordering::SeqCst) == 1
    }
}

// An output that fails at its `fail`th write.
#[derive(Default)]
struct Output {
    text: Mutex<Vec<u8>>,
    writes: usize,
    fail: Vec<usize>,
}

impl Output {
    fn text(&self) -> String {
        String::from_utf8(self.text.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Output {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.fail.contains(&self.writes) {
            return Err(io::Error::other("write failed"));
        }
        self.text.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn keys(pieces: &[&[u8]], screen: &Fake, output: &mut Output) -> Result<Option<Vec<usize>>, String> {
    let (_send, stop) = watch::channel(false);
    raw_checkbox("Pick", &items(), &mut chunks(pieces), output, screen, stop).await
}

async fn numbers(text: &str, output: &mut Output) -> Result<Option<Vec<usize>>, String> {
    let pieces: &[&[u8]] = &[text.as_bytes()];
    let pieces = if text.is_empty() { &[] } else { pieces };
    line_checkbox("Pick", &items(), &mut chunks(pieces), output).await
}

#[tokio::test]
async fn without_a_terminal_a_numbered_answer_is_read() {
    let mut output = Output::default();
    assert_eq!(numbers("2\n", &mut output).await, Ok(Some(vec![1])));
    assert_eq!(
        output.text(),
        "Pick\n  1) alpha  first\n  2) beta\n  3) gamma  third\nChoose (numbers like 1,3 or \"all\", empty for none): "
    );
    assert_eq!(numbers("\n", &mut Output::default()).await, Ok(Some(vec![])));
}

#[tokio::test]
async fn without_a_terminal_it_asks_once_more_then_fails() {
    let mut output = Output::default();
    assert_eq!(numbers("9\n2\n", &mut output).await, Ok(Some(vec![1])));
    let said = "invalid choice \"9\": enter numbers from 1 to 3, or \"all\"\n";
    assert!(output.text().contains(said), "{}", output.text());
    let failed = numbers("9\nzzz\n", &mut Output::default()).await;
    assert_eq!(
        failed,
        Err("invalid choice \"zzz\": enter numbers from 1 to 3, or \"all\"".into())
    );
}

#[tokio::test]
async fn without_a_terminal_the_end_of_input_gives_none() {
    assert_eq!(numbers("", &mut Output::default()).await, Ok(None));
    assert_eq!(numbers("x\n", &mut Output::default()).await, Ok(None));
}

// The line ends of readline, also cut between two pieces, and a last line without one.
#[tokio::test]
async fn lines_end_as_readline_ends_them() {
    for pieces in [
        &[b"9\r".as_slice(), b"\n2\r\n"][..],
        &[b"9\r2"],
        &["9\u{2028}2\u{2029}".as_bytes()],
        &[b"9\n", b"2"],
        &[b"9\n\xe2", b"\x80\xa8"],
    ] {
        let got = line_checkbox("Pick", &items(), &mut chunks(pieces), &mut Output::default()).await;
        let expected = if pieces[0].ends_with(b"\xe2") { vec![] } else { vec![1] };
        assert_eq!(got, Ok(Some(expected)), "{pieces:?}");
    }
}

#[tokio::test]
async fn keys_select_enter_confirms_and_raw_mode_is_restored() {
    let (screen, mut output) = (Fake::default(), Output::default());
    let got = keys(&[b"j", b" ", b"\x1b[B", b" ", b"\r"], &screen, &mut output).await;
    assert_eq!(got, Ok(Some(vec![1, 2])));
    assert!(screen.restored());
    assert!(
        output
            .text()
            .starts_with("\x1b[?25lPick\n> [ ] alpha  first\n  [ ] beta\n")
    );
    assert!(output.text().contains("\x1b[5A\r\x1b[JPick\n"));
    assert!(output.text().ends_with("enter confirms, q cancels)\n\x1b[?25h"));
}

#[tokio::test]
async fn arrows_in_both_modes_modified_arrows_k_and_newline() {
    let pieces: &[&[u8]] = &[
        b"\x1b[B",
        b"\x1b[1;5B",
        b"\x1b[A",
        b"\x1bOA",
        b"\x1bOB",
        b"\x1b[C",
        b"k",
        b"j",
        b" ",
        b"\n",
    ];
    assert_eq!(
        keys(pieces, &Fake::default(), &mut Output::default()).await,
        Ok(Some(vec![1]))
    );
}

#[tokio::test]
async fn the_cursor_moves_on_the_screen() {
    let mut output = Output::default();
    assert_eq!(
        keys(&[b"\x1b[A", b"\r"], &Fake::default(), &mut output).await,
        Ok(Some(vec![]))
    );
    assert!(output.text().contains("> [ ] gamma  third"));
    assert!(output.text().contains("  [ ] beta\n"));
}

#[tokio::test]
async fn a_toggles_all_and_capitals_work() {
    let got = keys(&[b"a\r"], &Fake::default(), &mut Output::default()).await;
    assert_eq!(got, Ok(Some(vec![0, 1, 2])));
    let got = keys(&[b"AAa\rq"], &Fake::default(), &mut Output::default()).await;
    assert_eq!(got, Ok(Some(vec![0, 1, 2])));
}

#[tokio::test]
async fn q_escape_and_ctrl_c_cancel_and_restore() {
    for key in [b"q".as_slice(), b"Q", b"\x1b", b"\x03", b"\x1bx"] {
        let (screen, mut output) = (Fake::default(), Output::default());
        // What comes after it is not read.
        assert_eq!(keys(&[key, b" \r"], &screen, &mut output).await, Ok(None), "{key:?}");
        assert!(screen.restored() && output.text().ends_with("\x1b[?25h"));
    }
}

#[tokio::test]
async fn end_of_input_cancels_and_restores() {
    let screen = Fake::default();
    assert_eq!(keys(&[], &screen, &mut Output::default()).await, Ok(None));
    assert!(screen.restored());
}

#[tokio::test]
async fn rows_are_cut_to_the_width_of_a_narrow_terminal() {
    let screen = Fake {
        columns: Some(12),
        ..Fake::default()
    };
    let (_send, stop) = watch::channel(false);
    let mut output = Output::default();
    let title = "Which kinds of proxy?";
    let got = raw_checkbox(title, &items(), &mut chunks(&[b"q"]), &mut output, &screen, stop).await;
    assert_eq!(got, Ok(None));
    assert!(output.text().contains("Which kinds\n"), "{}", output.text());
    assert!(
        output.text().contains("\n  [ ] beta\n  [ ] gamma\n"),
        "{}",
        output.text()
    );
    // A width of 1 or 0 keeps one sign.
    let screen = Fake {
        columns: Some(0),
        ..Fake::default()
    };
    let mut output = Output::default();
    assert_eq!(keys(&[b"q"], &screen, &mut output).await, Ok(None));
    assert!(output.text().contains("P\n>\n \n"), "{}", output.text());
}

#[tokio::test]
async fn an_error_while_drawing_restores_the_terminal() {
    // The second write is the first draw, the third the draw after a key.
    for fail in [2, 3] {
        let screen = Fake::default();
        let mut output = Output {
            fail: vec![fail],
            ..Output::default()
        };
        let got = keys(&[b"j"], &screen, &mut output).await;
        assert_eq!(got, Err("write failed".into()));
        assert!(screen.restored());
    }
}

#[tokio::test]
async fn a_terminal_that_is_gone_does_not_stop_the_answer() {
    // The last write, which shows the cursor again, fails; so does raw mode on a terminal that is gone.
    let mut output = Output {
        fail: vec![4],
        ..Output::default()
    };
    assert_eq!(keys(&[b"\r"], &Fake::default(), &mut output).await, Ok(Some(vec![])));
    let screen = Fake {
        refuses: true,
        ..Fake::default()
    };
    assert_eq!(
        keys(&[b"\r"], &screen, &mut Output::default()).await,
        Err("no terminal".into())
    );
}

#[tokio::test]
async fn a_stop_cancels_the_selection() {
    let screen = Fake::default();
    let (_send, receive) = mpsc::channel(1);
    let mut input = Chunks::from(receive);
    let (stop_now, stop) = watch::channel(false);
    let (items, mut output) = (items(), Output::default());
    let picking = raw_checkbox("Pick", &items, &mut input, &mut output, &screen, stop);
    let (got, ()) = tokio::join!(picking, async {
        tokio::task::yield_now().await;
        stop_now.send(true).unwrap();
    });
    assert_eq!(got, Ok(None));
    assert!(screen.restored());
}

#[tokio::test]
async fn an_input_error_fails_the_selection() {
    let broken = || {
        let (send, receive) = mpsc::channel(1);
        send.try_send(Err(io::Error::other("input broke"))).unwrap();
        Chunks::from(receive)
    };
    let mut input = broken();
    let (_send, stop) = watch::channel(false);
    let screen = Fake::default();
    let got = raw_checkbox("Pick", &items(), &mut input, &mut Output::default(), &screen, stop).await;
    assert_eq!(got, Err("input broke".into()));
    assert!(screen.restored());
    let mut input = broken();
    let got = line_checkbox("Pick", &items(), &mut input, &mut Output::default()).await;
    assert_eq!(got, Err("input broke".into()));
}

#[tokio::test]
async fn a_stop_that_nothing_can_set_any_more_stops_nothing() {
    let (send, stop) = watch::channel(false);
    drop(send);
    let (screen, mut output) = (Fake::default(), Output::default());
    let got = raw_checkbox("Pick", &items(), &mut chunks(&[b" \r"]), &mut output, &screen, stop).await;
    assert_eq!(got, Ok(Some(vec![0])));
}

#[test]
fn a_choice_is_digits_alone() {
    for bad in ["1x", "+1", "x1"] {
        assert!(parse_number_selection(bad, 3).is_err(), "{bad}");
    }
}

// The LF of a CR LF that came in two pieces is one end, and the next LF is a line of its own.
#[tokio::test]
async fn a_line_feed_of_its_own_piece_ends_the_line_of_the_carriage_return_only() {
    let pieces: &[&[u8]] = &[b"9\r", b"\n", b"\n"];
    let got = line_checkbox("Pick", &items(), &mut chunks(pieces), &mut Output::default()).await;
    assert_eq!(got, Ok(Some(vec![])));
}

#[tokio::test]
async fn a_last_line_without_an_end_is_read_once() {
    assert_eq!(numbers("9", &mut Output::default()).await, Ok(None));
}

// A signal that comes while the reader waits for input does not end the wait.
#[test]
fn a_signal_does_not_end_the_wait_for_input() {
    use std::os::unix::thread::JoinHandleExt;
    extern "C" fn nothing(_: libc::c_int) {}
    // SAFETY: sigaction is a plain C struct; all zeros is a value of it, without SA_RESTART.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = nothing as *const () as usize;
    // SAFETY: the handler does nothing, so it may run at any time.
    assert_eq!(
        unsafe { libc::sigaction(libc::SIGUSR1, &raw const action, std::ptr::null_mut()) },
        0
    );
    let (input, _typed) = io::pipe().unwrap();
    let (woken, mut wake) = io::pipe().unwrap();
    let thread = std::thread::spawn(move || wait_for_input(input.as_raw_fd(), &woken));
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        // SAFETY: the thread is not joined yet, so its id is that of this thread.
        unsafe { libc::pthread_kill(thread.as_pthread_t() as libc::pthread_t, libc::SIGUSR1) };
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(!thread.is_finished(), "the wait ended");
    wake.write_all(&[0]).unwrap();
    assert!(!thread.join().unwrap());
}

// The end of the picker wins over input that is there at the same time.
#[test]
fn the_end_of_the_picker_ends_the_wait_also_with_input_there() {
    let (input, mut typed) = io::pipe().unwrap();
    let (woken, mut wake) = io::pipe().unwrap();
    typed.write_all(b"x").unwrap();
    assert!(wait_for_input(input.as_raw_fd(), &woken));
    wake.write_all(&[0]).unwrap();
    assert!(!wait_for_input(input.as_raw_fd(), &woken));
}

// A source of pieces that stays with the test, as the reader of the program stays with the program.
#[derive(Clone, Default)]
struct Shared {
    pieces: Arc<Mutex<VecDeque<io::Result<Vec<u8>>>>>,
    calls: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
    // Not ready until it says so: nothing is taken before that.
    closed: Arc<AtomicBool>,
}

impl Shared {
    fn with(pieces: &[&[u8]]) -> Shared {
        let shared = Shared::default();
        let pieces = pieces.iter().map(|piece| Ok(piece.to_vec()));
        shared.pieces.lock().unwrap().extend(pieces);
        shared
    }

    fn chunks(&self) -> Chunks {
        struct Held(Shared);
        impl Source for Held {
            fn next(&mut self) -> Boxed<'_, Option<io::Result<Vec<u8>>>> {
                self.0.calls.fetch_add(1, Ordering::SeqCst);
                Box::pin(async {
                    while self.0.closed.load(Ordering::SeqCst) {
                        tokio::task::yield_now().await;
                    }
                    self.0.pieces.lock().unwrap().pop_front()
                })
            }
        }
        impl Drop for Held {
            fn drop(&mut self) {
                self.0.dropped.fetch_add(1, Ordering::SeqCst);
            }
        }
        Chunks::from_source(Box::new(Held(self.clone())))
    }

    fn left(&self) -> usize {
        self.pieces.lock().unwrap().len()
    }

    fn drops(&self) -> usize {
        self.dropped.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn a_piece_behind_the_one_that_ends_the_picker_stays_in_the_source() {
    let source = Shared::with(&[b"\r", b"next\n"]);
    let (_send, stop) = watch::channel(false);
    let (screen, mut output) = (Fake::default(), Output::default());
    let mut input = source.chunks();
    let got = raw_checkbox("Pick", &items(), &mut input, &mut output, &screen, stop).await;
    assert_eq!(got, Ok(Some(vec![])));
    assert_eq!((source.calls.load(Ordering::SeqCst), source.left()), (1, 1));
    drop(input);
    assert_eq!(source.drops(), 1);

    let source = Shared::with(&[b"2\n", b"next\n"]);
    let mut input = source.chunks();
    let got = line_checkbox("Pick", &items(), &mut input, &mut Output::default()).await;
    assert_eq!(got, Ok(Some(vec![1])));
    assert_eq!(source.left(), 1);
    drop(input);
    assert_eq!(source.drops(), 1);
}

#[tokio::test]
async fn a_picker_that_is_dropped_or_stopped_takes_nothing() {
    let source = Shared::with(&[b"\r"]);
    source.closed.store(true, Ordering::SeqCst);
    let (_send, stop) = watch::channel(false);
    let (screen, mut output, items) = (Fake::default(), Output::default(), items());
    let mut input = source.chunks();
    {
        let picking = raw_checkbox("Pick", &items, &mut input, &mut output, &screen, stop);
        tokio::select! {
            biased;
            got = picking => panic!("{got:?}"),
            () = tokio::task::yield_now() => {}
        }
    }
    assert!(screen.restored());
    drop(input);
    assert_eq!((source.left(), source.drops()), (1, 1));

    // A stop that is there already: no piece is asked for.
    let source = Shared::with(&[b"\r"]);
    let (stop_now, stop) = watch::channel(true);
    let got = raw_checkbox(
        "Pick",
        &items,
        &mut source.chunks(),
        &mut output,
        &Fake::default(),
        stop,
    )
    .await;
    drop(stop_now);
    assert_eq!(got, Ok(None));
    assert_eq!(
        (source.calls.load(Ordering::SeqCst), source.left(), source.drops()),
        (0, 1, 1)
    );
}

#[tokio::test]
async fn an_error_and_an_end_of_a_source_are_as_those_of_a_channel() {
    for numbered in [false, true] {
        for broken in [false, true] {
            let source = Shared::default();
            if broken {
                let error = Err(io::Error::other("input broke"));
                source.pieces.lock().unwrap().push_back(error);
            }
            let (_send, stop) = watch::channel(false);
            let (screen, mut output) = (Fake::default(), Output::default());
            let mut input = source.chunks();
            let got = if numbered {
                line_checkbox("Pick", &items(), &mut input, &mut output).await
            } else {
                raw_checkbox("Pick", &items(), &mut input, &mut output, &screen, stop).await
            };
            let want = if broken { Err("input broke".into()) } else { Ok(None) };
            assert_eq!(got, want, "{numbered} {broken}");
            drop(input);
            assert_eq!(source.drops(), 1);
        }
    }
}
