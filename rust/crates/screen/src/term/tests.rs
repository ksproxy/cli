use super::*;
use crate::keys::ESC_WAIT_MS;
use crate::keys::Key;
use crate::testing::{Grid, Pad};
use ksp_base::answers;

struct Setup {
    output: Grid,
    input: Arc<Pad>,
    screen: Term,
    now: Duration,
    // The reader that open gave, held as the caller holds it.
    keys: Option<Box<dyn Keys>>,
}

impl Setup {
    fn sized(columns: usize, rows: usize) -> Setup {
        let output = Grid::new(columns, rows);
        let input = Pad::new();
        let screen = Term::new(Arc::new(output.clone()), input.clone());
        Setup {
            output,
            input,
            screen,
            now: Duration::ZERO,
            keys: None,
        }
    }

    fn new() -> Setup {
        Setup::sized(40, 5)
    }

    fn opened() -> Setup {
        let mut t = Setup::new();
        t.open().expect("open");
        t
    }

    fn open(&mut self) -> io::Result<()> {
        self.keys = Some(self.screen.open()?);
        Ok(())
    }

    fn draw(&mut self, lines: &[&str]) {
        let lines = lines.iter().map(|&line| line.to_owned()).collect();
        self.screen.draw(lines, self.now);
    }

    fn advance(&mut self, ms: u64) -> Vec<Key> {
        let until = self.now + Duration::from_millis(ms);
        let mut keys = Vec::new();
        while let Some(due) = self.screen.next_timer().filter(|due| *due <= until) {
            self.now = due;
            keys.extend_from_slice(&self.screen.timers(due));
        }
        self.now = until;
        keys
    }

    fn pace(&mut self) {
        self.advance(100);
    }

    fn feed(&mut self, bytes: &str) -> Vec<Key> {
        self.screen.input(bytes.as_bytes(), self.now).to_vec()
    }

    fn page(&mut self, lines: &[&str]) {
        let lines: Vec<String> = lines.iter().map(|&line| line.to_owned()).collect();
        self.screen.page(&lines);
    }

    fn back(&mut self) {
        self.screen.back(self.now);
    }

    fn signal(&mut self, signal: Signal) {
        self.screen.signal(signal, self.now);
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.output.resize(columns, rows);
        self.signal(Signal::Resize);
    }

    // The terminal came back: the normal screen, the cursor, the wrapping, no paste mode, the normal input; no timer of
    // the screen is left, and nothing was written that the model does not know or that went past the edge of a row.
    fn came_back(&mut self) {
        let model = self.output.model();
        assert!(!model.alternate, "the normal screen");
        assert!(model.cursor_shown, "the cursor");
        assert!(model.wrap, "the wrapping");
        assert!(!model.paste, "paste mode off");
        assert!(!self.input.raw().on, "the normal input");
        assert_eq!(self.screen.next_timer(), None, "no timer left");
        assert!(model.unknown.is_empty(), "{:?}", model.unknown);
        assert!(model.overflows.iter().all(|(full, _)| !full), "{:?}", model.overflows);
    }
}

#[test]
fn fit_row_answers_as_node() {
    answers::check("start-screen.term", "fitRow", |args| {
        let line = ksp_base::js::to_text(&args[0]);
        let columns = args[1].as_u64().map_or(usize::MAX, |columns| columns as usize);
        Ok(fit_row(&line, columns).into())
    });
}

#[test]
fn fit_row_cuts_at_the_columns_and_keeps_only_known_codes() {
    assert_eq!(fit_row("abcdef", 4), "abcd");
    assert_eq!(fit_row("abc", 10), "abc");
    assert_eq!(fit_row("\u{1b}[7mab\u{1b}[0m", 2), "\u{1b}[7mab\u{1b}[0m");
    assert_eq!(fit_row("a\u{1b}[2Jb\u{1b}[34mc", 10), "abc");
    let status = "\u{1b}[32mUP\u{1b}[0m \u{1b}[33mW\u{1b}[31mD\u{1b}[0m";
    assert_eq!(fit_row(status, 10), status);
    let keys = "\u{1b}[1;36mv\u{1b}[0m \u{1b}[1;31mq\u{1b}[0m";
    assert_eq!(fit_row(keys, 3), keys);
    assert_eq!(fit_row("\u{1b}[1ma\u{1b}[36mb\u{1b}[1;32mc\u{1b}[36;1md", 10), "abcd");
    // The dimmed screen behind a box.
    assert_eq!(fit_row("\u{1b}[2mab\u{1b}[0m", 2), "\u{1b}[2mab\u{1b}[0m");
    assert_eq!(fit_row("ab\u{4e2d}", 3), "ab");
    assert_eq!(fit_row("a\u{4e2d}", 3), "a\u{4e2d}");
    assert_eq!(fit_row("e\u{fe0f}", 1), "e");
    assert_eq!(fit_row("e\u{fe0f}", 2), "e\u{fe0f}");
    let out = fit_row("a\u{1b}]0;title\u{7}b\rc\u{1b}", 100);
    assert!(!out.contains(['\u{1b}', '\r', '\u{7}']), "{out:?}");
    // A sequence that does not end is no code.
    assert_eq!(fit_row("\u{1b}[12", 100), "\\u001b[12");
}

#[test]
fn box_signs_take_one_place_each() {
    assert_eq!(fit_row(&"─".repeat(10), 10), "─".repeat(10));
    assert_eq!(fit_row(&"─".repeat(10), 4), "─".repeat(4));
    assert_eq!(fit_row("│ ▌ ┐", 5), "│ ▌ ┐");
}

#[test]
fn open_and_close_give_the_full_screen_and_raw_input_back() {
    let mut t = Setup::new();
    assert_eq!(t.screen.phase(), Phase::New);
    t.open().expect("open");
    assert_eq!(t.screen.phase(), Phase::Full);
    {
        let model = t.output.model();
        assert!(model.alternate && !model.cursor_shown && !model.wrap && model.paste);
    }
    assert!(t.input.raw().on);
    assert_eq!(t.input.raw().reading, 1);
    t.screen.close();
    t.screen.close();
    assert_eq!(t.screen.phase(), Phase::Closed);
    t.came_back();
    assert_eq!(t.screen.take_end(), None);
    t.keys = None;
    assert_eq!(t.input.raw().reading, 0);
}

#[test]
fn open_once_only_and_a_failed_open_puts_everything_back() {
    let mut t = Setup::opened();
    let again = t.open().err().map(|error| error.to_string());
    assert_eq!(again.as_deref(), Some("the screen was opened before"));
    t.screen.close();
    t.came_back();
    let mut raw = Setup::new();
    raw.input.raw().fail = Some("no raw".into());
    assert_eq!(
        raw.open().err().map(|error| error.to_string()).as_deref(),
        Some("no raw")
    );
    assert_eq!(raw.screen.phase(), Phase::Closed);
    raw.came_back();
    let mut out = Setup::new();
    out.output.fail_next("no write", 1);
    assert_eq!(
        out.open().err().map(|error| error.to_string()).as_deref(),
        Some("no write")
    );
    out.came_back();
}

#[test]
fn a_dropped_screen_gives_the_terminal_back() {
    let t = Setup::opened();
    let output = t.output.clone();
    let input = t.input.clone();
    drop(t);
    assert!(!output.model().alternate);
    assert!(!input.raw().on);
}

#[test]
fn the_size_is_that_of_the_output() {
    let t = Setup::sized(30, 7);
    assert_eq!(t.screen.size(), Size { columns: 30, rows: 7 });
    t.output.model().told = Some((None, Some(0)));
    assert_eq!(t.screen.size(), Size { columns: 80, rows: 24 });
}

#[test]
fn rows_are_placed_by_number_and_the_pace_is_kept() {
    let mut t = Setup::new();
    t.draw(&["early"]);
    assert_eq!(t.output.model().text, "");
    t.open().expect("open");
    t.draw(&["one", "two", "three"]);
    assert_eq!(t.output.screen_rows(), ["one", "two", "three", "", ""]);
    t.output.since();
    t.draw(&["one", "TWO", "three"]);
    t.draw(&["one", "TWO!", "three", "x", "y", "cut"]);
    assert_eq!(t.output.since(), "");
    assert!(t.screen.next_timer().is_some());
    // Before its time the timer does nothing.
    t.screen.timers(t.now);
    assert_eq!(t.output.since(), "");
    t.pace();
    let written = t.output.since();
    assert!(written.contains("\u{1b}[2;1H"));
    assert!(!written.contains("\u{1b}[1;1H"));
    assert_eq!(t.output.screen_rows(), ["one", "TWO!", "three", "x", "y"]);
    t.pace();
    t.draw(&["one", "TWO!", "three", "x", "y"]);
    assert_eq!(t.output.since(), "");
    t.pace();
    t.draw(&[&"z".repeat(60)]);
    assert_eq!(t.output.screen_rows()[0], "z".repeat(40));
    t.screen.close();
    t.came_back();
}

#[test]
fn a_write_that_fails_ends_the_screen_the_paced_one_too() {
    let mut t = Setup::opened();
    t.output.fail_next("gone", 1);
    t.draw(&["a"]);
    assert_eq!(t.screen.phase(), Phase::Closed);
    assert_eq!(t.screen.take_end(), Some(End::Failed("gone".into())));
    let mut p = Setup::opened();
    p.draw(&["a"]);
    p.draw(&["b"]);
    p.output.fail_next("gone later", 1);
    p.pace();
    assert_eq!(p.screen.phase(), Phase::Closed);
    assert_eq!(p.screen.take_end(), Some(End::Failed("gone later".into())));
    let before = p.output.model().text.clone();
    p.draw(&["c"]);
    assert_eq!(p.output.model().text, before);
}

#[test]
fn a_lone_esc_waits_and_more_input_cancels_the_wait() {
    let mut t = Setup::opened();
    let mut keys = t.feed("ab");
    keys.extend(t.feed("\u{1b}[A"));
    assert_eq!(keys, [Key::Sign('a'), Key::Sign('b'), Key::Up]);
    assert_eq!(t.feed("\u{1b}"), []);
    assert!(t.screen.next_timer().is_some());
    assert_eq!(t.advance(ESC_WAIT_MS), [Key::Esc]);
    assert_eq!(t.feed("\u{1b}"), []);
    assert_eq!(t.feed("[B"), [Key::Down]);
    assert_eq!(t.screen.next_timer(), None);
    t.screen.close();
    t.came_back();
}

#[test]
fn a_sign_cut_in_two_by_the_reads_is_one_key() {
    let mut t = Setup::opened();
    let bytes = "é😀".as_bytes();
    let mut keys = t.screen.input(&bytes[..1], t.now).to_vec();
    keys.extend_from_slice(&t.screen.input(&bytes[1..4], t.now));
    keys.extend_from_slice(&t.screen.input(&bytes[4..], t.now));
    keys.extend_from_slice(&t.screen.input(b"\xff\xc3a", t.now));
    let signs = ['é', '😀', '\u{fffd}', '\u{fffd}', 'a'];
    assert_eq!(keys, signs.map(Key::Sign));
}

#[test]
fn the_end_of_the_input_and_errors_of_the_streams_end_the_screen() {
    let mut a = Setup::opened();
    assert!(a.screen.input(b"", a.now).is_empty());
    assert_eq!(a.screen.take_end(), Some(End::InputEnded));
    assert_eq!(a.screen.take_end(), None);
    a.came_back();
    let mut c = Setup::opened();
    c.screen.input_failed(&io::Error::other("stream"));
    assert_eq!(c.screen.take_end(), Some(End::Failed("stream".into())));
    c.came_back();
    // After the end nothing ends it again.
    c.screen.input_failed(&io::Error::other("again"));
    c.signal(Signal::Terminate);
    assert_eq!(c.screen.take_end(), None);
    assert!(c.screen.input(b"x", c.now).is_empty());
}

#[test]
fn sigterm_and_sighup_end_the_screen_and_sigint_is_the_callers() {
    let mut t = Setup::opened();
    t.signal(Signal::Interrupt);
    assert_eq!(t.screen.phase(), Phase::Full);
    for signal in [Signal::Terminate, Signal::HangUp] {
        let mut s = Setup::opened();
        s.signal(signal);
        assert_eq!(s.screen.take_end(), Some(End::Signal(signal)));
        s.came_back();
    }
}

#[test]
fn a_resize_draws_every_row_again() {
    let mut t = Setup::opened();
    t.draw(&["one", "two"]);
    t.output.since();
    t.pace();
    t.resize(20, 3);
    assert_eq!(t.screen.size(), Size { columns: 20, rows: 3 });
    t.pace();
    assert_eq!(t.output.screen_rows(), ["one", "two", ""]);
    assert!(t.output.since().contains("\u{1b}[1;1H"));
}

#[test]
fn after_a_stop_raw_mode_and_the_modes_are_set_again() {
    let mut t = Setup::opened();
    t.draw(&["one"]);
    t.output.since();
    t.input.raw().calls.clear();
    t.signal(Signal::Continue);
    assert_eq!(t.input.raw().calls, [false, true]);
    let written = t.output.since();
    let modes = written.find("\u{1b}[?25l\u{1b}[?7l\u{1b}[?2004h").expect("the modes");
    assert!(written[modes..].contains("\u{1b}[1;1H"));
    t.input.raw().fail = Some("lost".into());
    t.signal(Signal::Continue);
    assert_eq!(t.screen.take_end(), Some(End::Failed("lost".into())));
    t.came_back();
}

#[test]
fn a_terminal_that_is_gone_does_not_stop_the_close() {
    let mut t = Setup::opened();
    t.draw(&["a"]);
    t.draw(&["b"]);
    assert!(t.screen.next_timer().is_some());
    t.output.fail_next("gone", 1);
    t.screen.close();
    assert_eq!(t.screen.next_timer(), None);
    assert!(!t.input.raw().on);
}

#[test]
fn a_page_shows_plain_lines_whole_and_back_paints_again() {
    let mut t = Setup::sized(20, 5);
    t.open().expect("open");
    t.draw(&["one", "two"]);
    t.draw(&["one", "three"]);
    let long = format!(" {} end", "x".repeat(50));
    t.page(&["", &long, "a\u{1b}[2Jb \u{1b}[1;36mn\u{1b}[0m"]);
    assert_eq!(t.screen.phase(), Phase::Full);
    {
        let model = t.output.model();
        assert!(!model.alternate && model.wrap && model.cursor_shown);
        assert!(model.paste, "a paste on the page is not read as typed keys");
    }
    assert!(t.input.raw().on, "the keys stay with the screen");
    let written = t.output.since();
    assert!(
        written.contains(&format!("\n{long}\nab \u{1b}[1;36mn\u{1b}[0m\n")),
        "{written:?}"
    );
    assert_eq!(t.screen.next_timer(), None, "the held draw is dropped");
    t.draw(&["one", "four"]);
    t.resize(30, 6);
    assert_eq!(t.output.since(), "");
    t.signal(Signal::Continue);
    t.pace();
    assert_eq!(t.output.since(), "\u{1b}[?2004h");
    assert!(t.input.raw().on);
    t.page(&["more"]);
    assert_eq!(t.output.since(), "more\n");
    assert_eq!(t.feed("n"), [Key::Sign('n')]);
    t.back();
    t.back();
    t.pace();
    {
        let model = t.output.model();
        assert!(model.alternate && !model.cursor_shown && !model.wrap);
        assert_eq!(model.switches, ["alternate", "normal", "alternate"]);
    }
    assert_eq!(t.output.screen_rows()[..2], ["one", "four"]);
    t.screen.close();
    t.came_back();
}

#[test]
fn a_page_is_nothing_before_and_after_the_full_screen() {
    let mut t = Setup::new();
    t.page(&["early"]);
    t.back();
    assert_eq!(t.output.model().text, "");
    t.open().expect("open");
    t.page(&["here"]);
    t.output.since();
    t.screen.close();
    assert_eq!(t.output.since(), "\u{1b}[?2004l");
    t.came_back();
    t.page(&["late"]);
    t.back();
    assert_eq!(t.output.since(), "");
}

#[test]
fn a_write_that_fails_ends_the_screen_on_the_way_to_a_page_and_back() {
    for to_page in [true, false] {
        let mut t = Setup::opened();
        if !to_page {
            t.page(&["x"]);
        }
        t.output.fail_next("gone", 1);
        if to_page {
            t.page(&["y"]);
        } else {
            t.back();
        }
        assert_eq!(t.screen.phase(), Phase::Closed, "{to_page}");
        assert_eq!(t.screen.take_end(), Some(End::Failed("gone".into())));
        t.came_back();
    }
}

#[test]
fn a_paste_on_the_page_comes_as_a_paste() {
    let mut t = Setup::opened();
    t.page(&["here"]);
    assert_eq!(t.feed("\u{1b}[200~cqy\u{1b}[201~"), [Key::Paste("cqy".into())]);
    t.screen.close();
    t.came_back();
}

#[test]
fn back_paints_every_row_again() {
    let mut t = Setup::sized(20, 5);
    t.open().expect("open");
    t.draw(&["one", "two"]);
    t.page(&["here"]);
    t.back();
    t.pace();
    assert_eq!(t.output.screen_rows()[..2], ["one", "two"]);
    t.screen.close();
    t.came_back();
}

#[test]
fn after_back_a_stop_writes_the_modes_and_a_close_leaves() {
    let mut t = Setup::opened();
    t.page(&["here"]);
    t.back();
    t.output.since();
    t.signal(Signal::Continue);
    assert!(t.output.since().contains("\u{1b}[?25l\u{1b}[?7l\u{1b}[?2004h"));
    t.screen.close();
    assert!(t.output.since().contains("\u{1b}[?1049l"));
    t.came_back();
}

#[test]
fn a_close_with_the_page_shown_whose_write_fails_turns_raw_mode_off() {
    let mut t = Setup::opened();
    t.page(&["here"]);
    t.output.fail_next("gone", 1);
    t.screen.close();
    assert_eq!(t.screen.phase(), Phase::Closed);
    assert!(!t.input.raw().on);
}
