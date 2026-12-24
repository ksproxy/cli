use super::*;
use ksp_base::answers;
use serde_json::{Value, json};

use Key::*;

// The keys as a list of the test's own, to compare them.
fn read_keys(text: &str, state: &State) -> (Vec<Key>, State) {
    let (keys, state) = super::read_keys(text, state);
    (keys.to_vec(), state)
}

fn flush_keys(state: &State) -> (Vec<Key>, State) {
    let (keys, state) = super::flush_keys(state);
    (keys.to_vec(), state)
}

fn name(key: &Key) -> Value {
    let text = match key {
        Up => "up",
        Down => "down",
        Left => "left",
        Right => "right",
        Home => "home",
        End => "end",
        PageUp => "pageup",
        PageDown => "pagedown",
        Delete => "delete",
        Enter => "enter",
        Esc => "esc",
        Tab => "tab",
        Backspace => "backspace",
        Space => "space",
        CtrlC => "ctrl-c",
        Sign(sign) => return sign.to_string().into(),
        Paste(text) => return json!({ "paste": &**text }),
    };
    text.into()
}

fn answer(keys: Vec<Key>, state: State) -> Value {
    let keys: Vec<Value> = keys.iter().map(name).collect();
    json!({"keys": keys, "state": {"pending": &*state.pending, "paste": state.paste, "text": &*state.text}})
}

fn state_of(value: &Value) -> State {
    if value.is_null() || answers::is_undefined(value) {
        return State::default();
    }
    State {
        pending: value["pending"].as_str().unwrap_or_default().into(),
        paste: value["paste"] == true,
        text: value["text"].as_str().unwrap_or_default().into(),
    }
}

#[test]
fn read_keys_answers_as_node() {
    answers::check("start-screen.keys", "readKeys", |args| {
        let state = state_of(args.get(1).unwrap_or(&Value::Null));
        let (keys, state) = read_keys(args[0].as_str().ok_or("no text")?, &state);
        Ok(answer(keys, state))
    });
}

#[test]
fn flush_keys_answers_as_node() {
    answers::check("start-screen.keys", "flushKeys", |args| {
        let (keys, state) = flush_keys(&state_of(&args[0]));
        Ok(answer(keys, state))
    });
}

fn read_all(chunks: &[&str]) -> (Vec<Key>, State) {
    let mut keys = Vec::new();
    let mut state = State::default();
    for chunk in chunks {
        let (more, next) = read_keys(chunk, &state);
        keys.extend(more);
        state = next;
    }
    (keys, state)
}

fn keys_of(chunks: &[&str]) -> Vec<Key> {
    read_all(chunks).0
}

fn sign(text: &str) -> Vec<Key> {
    text.chars().map(Sign).collect()
}

fn paste(text: &str) -> Key {
    Paste(text.into())
}

fn open(text: &str) -> State {
    read_keys(text, &State::default()).1
}

#[test]
fn the_named_keys() {
    assert_eq!(
        keys_of(&["\r\n\t\u{7f}\u{8}\u{3} "]),
        [Enter, Enter, Tab, Backspace, Backspace, CtrlC, Space]
    );
    assert_eq!(keys_of(&["\u{1b}[A\u{1b}[B\u{1b}[C\u{1b}[D"]), [Up, Down, Right, Left]);
    assert_eq!(
        keys_of(&["\u{1b}OA\u{1b}OB\u{1b}OC\u{1b}OD\u{1b}OH\u{1b}OF"]),
        [Up, Down, Right, Left, Home, End]
    );
    assert_eq!(keys_of(&["\u{1b}[H\u{1b}[F"]), [Home, End]);
    assert_eq!(
        keys_of(&["\u{1b}[1~\u{1b}[7~\u{1b}[4~\u{1b}[8~\u{1b}[3~\u{1b}[5~\u{1b}[6~"]),
        [Home, Home, End, End, Delete, PageUp, PageDown]
    );
}

#[test]
fn a_typed_sign_is_a_key_of_its_own() {
    assert_eq!(keys_of(&["jkq/?A"]), sign("jkq/?A"));
    assert_eq!(keys_of(&["é中😀"]), sign("é中😀"));
}

#[test]
fn other_control_signs_give_nothing() {
    assert_eq!(keys_of(&["\u{0}\u{1}\u{4}\u{1a}\u{1f}\u{80}\u{9b}\u{9f}"]), []);
}

#[test]
fn an_arrow_in_pieces_is_one_key() {
    assert_eq!(keys_of(&["\u{1b}", "[A"]), [Up]);
    assert_eq!(keys_of(&["\u{1b}[", "B"]), [Down]);
    assert_eq!(keys_of(&["\u{1b}", "[", "C"]), [Right]);
    assert_eq!(keys_of(&["\u{1b}", "O", "D"]), [Left]);
    assert_eq!(keys_of(&["\u{1b}[5", "~"]), [PageUp]);
}

#[test]
fn the_start_of_a_sequence_waits_in_the_state() {
    assert_eq!(open("j").pending, "");
    assert_eq!(open("j\u{1b}").pending, "\u{1b}");
    assert_eq!(open("\u{1b}[1;").pending, "\u{1b}[1;");
    assert_eq!(open("\u{1b}O").pending, "\u{1b}O");
    assert_eq!(keys_of(&["j\u{1b}"]), sign("j"));
}

#[test]
fn after_the_wait_a_lone_esc_is_esc_and_the_start_of_a_sequence_is_dropped() {
    assert_eq!(ESC_WAIT_MS, 50);
    assert!(flush_keys(&open("\u{1b}")) == (vec![Esc], State::default()));
    for start in ["\u{1b}[", "\u{1b}O", "\u{1b}[12;"] {
        assert_eq!(flush_keys(&open(start)).0, []);
    }
    assert!(flush_keys(&State::default()) == (vec![], State::default()));
}

#[test]
fn two_escs_the_first_is_esc_the_second_waits() {
    let (keys, state) = read_keys("\u{1b}\u{1b}", &State::default());
    assert_eq!(keys, [Esc]);
    assert_eq!(state.pending, "\u{1b}");
    assert_eq!(keys_of(&["\u{1b}\u{1b}[A"]), [Esc, Up]);
}

#[test]
fn esc_before_a_control_sign_or_a_sign_past_ascii_is_esc() {
    assert_eq!(keys_of(&["\u{1b}\r"]), [Esc, Enter]);
    assert_eq!(keys_of(&["\u{1b}\u{3}"]), [Esc, CtrlC]);
    assert_eq!(keys_of(&["\u{1b}é"]), [Esc, Sign('é')]);
    assert_eq!(keys_of(&["\u{1b}😀"]), [Esc, Sign('😀')]);
}

#[test]
fn esc_and_a_printable_sign_is_dropped_whole() {
    assert_eq!(keys_of(&["\u{1b}jk"]), sign("k"));
    assert_eq!(keys_of(&["\u{1b}", "q"]), []);
}

#[test]
fn unknown_sequences_are_dropped_whole() {
    assert_eq!(keys_of(&["\u{1b}[1;5Aj"]), sign("j"));
    assert_eq!(keys_of(&["\u{1b}[2~\u{1b}[15~\u{1b}[Zk"]), sign("k"));
    assert_eq!(keys_of(&["\u{1b}[?1;2c\u{1b}[I\u{1b}[O"]), []);
    assert_eq!(keys_of(&["\u{1b}OPq"]), sign("q"));
    assert_eq!(keys_of(&["\u{1b}[ AB"]), sign("B"));
}

#[test]
fn a_broken_sequence_is_dropped_and_the_sign_read_anew() {
    assert_eq!(keys_of(&["\u{1b}[1\u{3}"]), [CtrlC]);
    assert_eq!(keys_of(&["\u{1b}[\r"]), [Enter]);
    assert_eq!(keys_of(&["\u{1b}O\r"]), [Enter]);
    assert_eq!(keys_of(&["\u{1b}[1", "é"]), [Sign('é')]);
}

#[test]
fn a_sequence_longer_than_the_limit_is_dropped() {
    let long = format!("\u{1b}[{}", "1".repeat(40));
    let (keys, state) = read_keys(&long, &State::default());
    assert_eq!(keys, []);
    assert_eq!(state.pending, "");
    assert_eq!(keys_of(&[&long, "j"]), sign("j"));
    let (a, b) = (format!("\u{1b}[{}", "1".repeat(20)), format!("{}~j", "2".repeat(9)));
    assert_eq!(keys_of(&[&a, &b]), sign("j"));
    let mut state = State::default();
    for i in 0..100 {
        state = read_keys(if i == 0 { "\u{1b}[" } else { "1" }, &state).1;
    }
    assert!(state.pending.len() <= 32);
}

#[test]
fn a_paste_is_one_key_with_its_text() {
    assert_eq!(
        keys_of(&["a\u{1b}[200~q\rx\u{3}\u{1b}[A\u{1b}[201~b"]),
        [Sign('a'), paste("qx"), Sign('b')]
    );
    assert_eq!(
        keys_of(&["\u{1b}[20", "0~qq", "\u{1b}", "[201", "~j"]),
        [paste("qq"), Sign('j')]
    );
    let inside = open("\u{1b}[200~abc");
    assert!(inside.paste);
    assert_eq!(inside.text, "abc");
    assert_eq!(
        keys_of(&["\u{1b}[200~\u{1b}[200~q\u{1b}[201~k\u{1b}[201~j"]),
        [paste("q"), Sign('k'), Sign('j')]
    );
    assert_eq!(keys_of(&["\u{1b}[200~\u{1b}[201~"]), []);
    let (keys, state) = read_keys("\u{1b}", &inside);
    assert_eq!(keys, []);
    assert!(
        flush_keys(&state)
            == (
                vec![],
                State {
                    pending: "".into(),
                    paste: true,
                    text: "abc".into()
                }
            )
    );
}

#[test]
fn a_ctrl_c_alone_ends_a_paste() {
    let paste_open = open("\u{1b}[200~abc");
    assert!(read_keys("\u{3}", &paste_open) == (vec![CtrlC], State::default()));
    let waiting = open("\u{1b}[200~abc\u{1b}[2");
    assert_eq!(
        (&*waiting.pending, waiting.paste, &*waiting.text),
        ("\u{1b}[2", true, "abc")
    );
    assert!(read_keys("\u{3}", &waiting) == (vec![CtrlC], State::default()));
    assert_eq!(keys_of(&["\u{1b}[200~abc", "\u{3}", "q"]), [CtrlC, Sign('q')]);
    let (keys, state) = read_keys("a\u{3}", &paste_open);
    assert_eq!(keys, []);
    assert_eq!(state.text, "abca");
    assert_eq!(read_keys("\u{3}\u{3}", &paste_open).0, []);
}

#[test]
fn a_paste_that_never_ends_keeps_only_its_first_70000_units() {
    let state = open(&format!("\u{1b}[200~{}", "a".repeat(80000)));
    assert_eq!(state.text.len(), 70000);
    // A sign of two units can be the last one: one unit past the limit, as in Node.
    let state = open(&format!("\u{1b}[200~{}😀bc", "a".repeat(69999)));
    assert_eq!(ksp_base::js::len(&state.text), 70001);
}

#[test]
fn debug_hides_what_was_typed() {
    let shown = format!(
        "{:?} {:?}",
        vec![Sign('z'), paste("hunter2")],
        open("\u{1b}[200~hunter2")
    );
    assert!(!shown.contains('z') && !shown.contains("hunter2"), "{shown}");
}

#[test]
fn debug_names_every_key() {
    let keys = [
        Up, Down, Left, Right, Home, End, PageUp, PageDown, Delete, Enter, Esc, Tab, Backspace, Space, CtrlC,
    ];
    let shown = format!("{keys:?}");
    assert_eq!(
        shown,
        "[Up, Down, Left, Right, Home, End, PageUp, PageDown, Delete, Enter, Esc, Tab, Backspace, Space, CtrlC]"
    );
}
