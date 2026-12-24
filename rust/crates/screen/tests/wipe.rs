//! No copy of a secret that is pasted on the bottom line of the screen stays in the memory of the process. The process
//! searches its own memory for the end of a marker that is pasted, as UTF-8 and as UTF-32: a block of freed heap loses
//! its first bytes to the allocator.

#![cfg(target_os = "linux")]
// openpty is libc's.
#![allow(unsafe_code)]

use std::fs::File;
use std::hint::black_box;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::traits::Typed;
use ksp_base::{Env, js};
use ksp_screen::{Screen, ScreenOptions};
use ksp_secrets::cleared::Cleared;
use ksp_start::input::Input;
use ksp_start::io::{Io, Stream};
use ksp_start::screen_host::ScreenHost;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::{Host, StartOptions, start};
use serde_json::json;

// Generous: only so that a fault fails the test instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(60);

// The marker with each byte XOR MASK: the text itself stands nowhere in the program.
const MASK: u8 = 0x5a;
const LENGTH: usize = 48;
// Enough of its end that no other text of the program has it, and past what the allocator overwrites.
const TAIL: usize = 24;
// How far apart the signs of a list of keys lie, one key for each.
const KEY: usize = 24;
// The signs of a list of keys that are looked for: a freed one may keep a part.
const FEW: usize = 8;
// The copies of the check of the search, closer than two pieces overlap.
const PLACES: usize = 512;
const APART: usize = 256;

fn masked(at: usize) -> u8 {
    // Letters, each in a place of its own.
    (b'a' + u8::try_from((at * 7 + at / 26) % 26).expect("a letter")) ^ MASK
}

fn sign(at: usize) -> u8 {
    black_box(masked(at)) ^ black_box(MASK)
}

// What a search reads into, made once before anything is searched for: a search that takes memory and gives it back
// writes over the very blocks that were freed.
struct Search {
    maps: String,
    piece: Vec<u8>,
}

// Where in the first `here` bytes of the piece the signs begin, each `step` bytes after the one before. Past the four of
// a sign, a key has bytes of its own. The C library looks for the first sign: a debug build looks at each byte slowly.
fn places<'a>(piece: &'a [u8], here: usize, step: usize, hidden: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let length = (hidden.len() - 1) * step + 1;
    let first = i32::from(hidden[0] ^ MASK);
    let end = here.min((piece.len() + 1).saturating_sub(length));
    let mut from = 0;
    std::iter::from_fn(move || {
        let rest = piece.get(from..end).filter(|rest| !rest.is_empty())?;
        // SAFETY: memchr reads at most the bytes of the slice.
        let found = unsafe { libc::memchr(rest.as_ptr().cast(), first, rest.len()) };
        if found.is_null() {
            return None;
        }
        let at = from + (found as usize - rest.as_ptr() as usize);
        from = at + 1;
        Some(at)
    })
    .filter(move |at| {
        let window = &piece[*at..*at + length];
        window
            .iter()
            .step_by(step)
            .zip(hidden)
            .all(|(byte, hidden)| byte ^ MASK == *hidden)
            && window
                .iter()
                .enumerate()
                .all(|(at, byte)| at % step == 0 || at % step >= 4 || *byte == 0)
    })
}

// How often the end of the marker stands in the memory that this process can write. It builds no copy of it.
fn copies(search: &mut Search) -> usize {
    spread(search).iter().sum()
}

// The same, apart: in UTF-8, in UTF-32 and in a list of keys.
fn spread(search: &mut Search) -> [usize; 3] {
    let Search { maps, piece } = search;
    maps.clear();
    File::open("/proc/self/maps")
        .and_then(|mut file| file.read_to_string(maps))
        .expect("the maps");
    let mut memory = File::open("/proc/self/mem").expect("the memory");
    // What the search itself read is no copy.
    let own = piece.as_ptr() as u64..piece.as_ptr() as u64 + piece.len() as u64;
    let mut found = [0; 3];
    let tail: [u8; TAIL] = std::array::from_fn(|at| masked(LENGTH - TAIL + at));
    for line in maps.lines() {
        let mut words = line.split(' ');
        let (Some(range), Some(modes)) = (words.next(), words.next()) else {
            continue;
        };
        if !modes.starts_with("rw") {
            continue;
        }
        let (from, to) = range.split_once('-').expect("a range");
        let mut at = u64::from_str_radix(from, 16).expect("a number");
        let to = u64::from_str_radix(to, 16).expect("a number");
        while at < to {
            // Pieces overlap, so that a marker that lies across two is found, once.
            let length = usize::try_from(to - at).unwrap_or(usize::MAX).min(piece.len());
            let Some(piece) = piece.get_mut(..length) else { break };
            if memory.seek(SeekFrom::Start(at)).is_err() || memory.read_exact(piece).is_err() {
                break;
            }
            // What starts in the overlap is left to the next piece, which has the whole of it.
            let last = at + (length as u64) >= to;
            let here = if last { length } else { length - TAIL * KEY };
            for (step, found) in [1, 4, KEY].into_iter().zip(&mut found) {
                let signs = if step == KEY { FEW } else { TAIL };
                *found += places(piece, here, step, &tail[TAIL - signs..])
                    .filter(|from| !own.contains(&(at + *from as u64)))
                    .count();
            }
            if last {
                break;
            }
            at += here as u64;
        }
    }
    found
}

#[derive(Default)]
struct Kept(Mutex<String>);

impl Kept {
    fn text(&self) -> String {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Stream for Kept {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn columns(&self) -> Option<u64> {
        Some(120)
    }
    fn rows(&self) -> Option<u64> {
        Some(24)
    }
    fn device(&self) -> Option<u64> {
        Some(1)
    }
}

async fn shows(kept: &Kept, text: &str) {
    let started = Instant::now();
    while !kept.text().contains(text) {
        assert!(started.elapsed() < DEADLINE, "waited for {text:?}: {:?}", kept.text());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// The bracketed paste of the marker in one piece, from a buffer that is wiped.
fn paste(typing: &mut File) {
    let mut bytes = Vec::with_capacity(LENGTH + 16);
    bytes.extend_from_slice(b"\x1b[200~");
    bytes.extend((0..LENGTH).map(sign));
    bytes.extend_from_slice(b"\x1b[201~");
    typing.write_all(&bytes).expect("pasted");
    bytes.fill(0);
    black_box(&bytes);
}

// The marker in one piece with no paste marks: each sign of it is a key of its own.
fn unmarked(typing: &mut File) {
    let mut bytes = Vec::with_capacity(LENGTH);
    bytes.extend((0..LENGTH).map(sign));
    typing.write_all(&bytes).expect("typed");
    bytes.fill(0);
    black_box(&bytes);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_copy_of_a_pasted_secret_stays_after_its_question() {
    let (mut own, mut other) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
    assert_eq!(failed, 0, "a terminal");
    // SAFETY: both are new descriptors that nothing else owns.
    let (mut typing, side) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };

    let mut search = Search {
        maps: String::with_capacity(1 << 20),
        piece: vec![0; 1 << 16],
    };

    // The search counts each place once, also where two pieces that it reads overlap: copies at many places, which lie
    // across the whole of several pieces.
    let mut many = vec![0_u8; PLACES * APART];
    for place in many.chunks_mut(APART) {
        for (at, byte) in place.iter_mut().take(LENGTH).enumerate() {
            *byte = sign(at);
        }
    }
    assert_eq!(spread(&mut search), [PLACES, 0, 0], "each place once");
    many.fill(0);
    black_box(&many);
    drop(many);

    // The search finds it while it is held, in both forms.
    let held: String = (0..LENGTH).map(|at| char::from(sign(at))).collect();
    let wide: Vec<char> = held.chars().collect();
    // At least: the making of them may leave a part of one somewhere.
    let [utf8, utf32, _] = spread(&mut search);
    assert!(utf8 >= 1 && utf32 >= 1, "the search itself: {utf8} {utf32}");
    drop(Cleared::from(held));
    let mut wide = wide;
    wide.fill('\0');
    black_box(&wide);
    drop(wide);
    assert_eq!(copies(&mut search), 0, "before");

    let folder = std::env::temp_dir().join(format!("ksc-wipe-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).expect("a folder");
    let folder = folder.to_str().expect("UTF-8").to_owned();
    let env: Env = [
        ("HOME", folder.clone()),
        ("KSPROXY_STATE_DIR", format!("{folder}/state")),
        ("PATH", folder.clone()),
        ("NO_COLOR", "1".to_owned()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    let kept = Arc::new(Kept::default());
    let screen = Screen::new(ScreenOptions {
        io: Io {
            stdout: kept.clone(),
            stderr: kept.clone(),
        },
        env: env.clone(),
        input: Input::from_fd(side.as_raw_fd()),
        signals: ProcessSignals::listen().expect("listen"),
        label: "default".to_owned(),
        several: false,
        serves: "--all".to_owned(),
        kinds: Arc::new(ksp_kinds::all()),
    });
    screen.open().expect("open");

    // A hidden question of the parts, as the passphrase of the store is.
    let asks = screen.terminal();
    let question = tokio::spawn(async move { asks.exclusive(true).await.ask("secret: ", None).await });
    shows(&kept, "secret: ").await;
    paste(&mut typing);
    // The paste is read before the Enter comes.
    tokio::time::sleep(Duration::from_millis(200)).await;
    typing.write_all(b"\r").expect("typed");
    let answer = tokio::time::timeout(DEADLINE, question)
        .await
        .expect("an end")
        .expect("no panic");
    let Typed::Text(answer) = answer else {
        panic!("no text");
    };
    assert!(js::len(&answer) == LENGTH, "the paste came whole");
    drop(Cleared::from(answer));
    assert_eq!(copies(&mut search), 0, "after a hidden question");

    // Pasted by a terminal that marks no paste.
    let asks = screen.terminal();
    let question = tokio::spawn(async move { asks.exclusive(true).await.ask("again: ", None).await });
    shows(&kept, "again: ").await;
    unmarked(&mut typing);
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The keys are gone by now; looked for before the question ends, so that little has been made since.
    assert_eq!(spread(&mut search)[2], 0, "a list of keys that is left");
    typing.write_all(b"\r").expect("typed");
    let answer = tokio::time::timeout(DEADLINE, question)
        .await
        .expect("an end")
        .expect("no panic");
    let Typed::Text(answer) = answer else {
        panic!("no text");
    };
    assert!(js::len(&answer) == LENGTH, "the text came whole");
    drop(Cleared::from(answer));
    assert_eq!(copies(&mut search), 0, "after a paste without marks");

    drop(screen);

    // The value of `s`, through a start: the target is skipped for the missing secret.
    let dir = std::path::PathBuf::from(&folder);
    let dir = dir.canonicalize().expect("its real path").display().to_string();
    std::fs::create_dir_all(format!("{dir}/c")).expect("the folder");
    let inventory = json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
        "http": [{ "name": "api", "baseUrl": "http://127.0.0.1:1/", "allow": ["GET /x"],
            "credentials": { "token": { "from": "secret", "key": "API_TOKEN" } } }]
    } });
    std::fs::write(format!("{dir}/c/inventory.json"), js::stringify(&inventory)).expect("the inventory");
    let ssh = format!("{dir}/ssh");
    // No program is started while this one is open for writing.
    ksp_base::started::spawn_alone(|| {
        let mut out = File::create(&ssh).expect("the stand-in");
        out.write_all(include_bytes!("../../ssh/tests/common/fake-ssh.sh"))
            .expect("written");
        out.set_permissions(std::fs::Permissions::from_mode(0o755))
            .expect("runnable");
    });
    let mut env = env;
    for (name, value) in [
        ("KSPROXY_CONFIG_DIR", format!("{dir}/c")),
        ("KSPROXY_STATE_DIR", format!("{dir}/s")),
        ("KSPROXY_SSH", ssh),
        ("PATH", std::env::var("PATH").unwrap_or_default()),
    ] {
        env.insert(name.to_owned(), value);
    }
    let kept = Arc::new(Kept::default());
    let io = Io {
        stdout: kept.clone(),
        stderr: kept.clone(),
    };
    let input = Input::from_fd(side.as_raw_fd());
    let signals = ProcessSignals::listen().expect("listen");
    let kinds = Arc::new(ksp_kinds::all());
    let screen = Arc::new(Screen::new(ScreenOptions {
        io: io.clone(),
        env: env.clone(),
        input: input.clone(),
        signals: signals.clone(),
        label: "default".to_owned(),
        several: false,
        serves: "--all".to_owned(),
        kinds: kinds.clone(),
    }));
    let mut host = Host::new(kinds, io, input, signals.clone());
    host.rows = Some(screen.rows());
    host.terminal = Some(screen.terminal());
    let as_host: Arc<dyn ScreenHost> = screen.clone();
    host.screen = Some(as_host);
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let done = tokio::spawn(start(options, env, host));
    shows(&kept, "(hidden, Enter to skip): ").await;
    typing.write_all(b"\r").expect("typed");
    shows(&kept, " following").await;
    typing.write_all(b"\t\x1b[B").expect("typed");
    shows(&kept, "s secret").await;
    typing.write_all(b"s").expect("typed");
    shows(&kept, "API_TOKEN (typed hidden): ").await;
    paste(&mut typing);
    tokio::time::sleep(Duration::from_millis(200)).await;
    typing.write_all(b"\r").expect("typed");
    // The store is new: it asks for its passphrase. Esc there, and the value is not saved.
    shows(&kept, "new passphrase").await;
    typing.write_all(b"\x1b").expect("typed");
    shows(&kept, "the store is locked").await;
    assert_eq!(copies(&mut search), 0, "after s");

    signals.send(Signal::Interrupt);
    let ended = tokio::time::timeout(DEADLINE, done)
        .await
        .expect("an end")
        .expect("no panic");
    assert_eq!(ended, Ok(0));
    std::fs::remove_dir_all(&folder).ok();
}
