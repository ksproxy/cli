//! Random worlds of folders, links, modes and variables, each built twice at one place: `installIcons` of the Node
//! version runs in one and `install_icons` in the other, each in a process of its own with the variables and the umask of
//! the world. After both, the answer and the whole tree are compared: names, kinds, modes, bytes, link targets, and
//! which files and folders were written to. Without Node 24 or later, or without src/, nothing is compared. More worlds,
//! or one again: `KSI_WORLDS=2000 KSI_SEED=1 KSI_NODE=/path/to/node cargo test -p ksp-screen beside_node`.
//!
//! Run as a user who is not root: root passes over the modes.

// umask is libc's.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::UnixListener;

use ksp_base::js;

use super::*;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const CHILD: &str = "KSI_CHILD";

/// The Rust side of one world: a test that does nothing unless the test beside it starts it.
#[test]
fn child() {
    let Ok(world) = std::env::var(CHILD) else { return };
    let (platform, umask) = world.split_once(':').expect("platform and umask");
    // SAFETY: sets the umask of this process, which runs this one test.
    unsafe { libc::umask(umask.parse().expect("a umask")) };
    let answer = install_icons(&Env::from_process(), platform);
    println!("\nANSWER:{}", js::stringify(&json!(answer)));
}

fn node() -> Option<String> {
    let named = std::env::var("KSI_NODE").ok();
    let found = named
        .into_iter()
        .chain(["/opt/node24/bin/node".to_owned(), "node".to_owned()])
        .find(|node| {
            let version = exec::command(node, &Env::from_process()).arg("--version").output();
            version.is_ok_and(|out| out.stdout.starts_with(b"v24.") || out.stdout.starts_with(b"v26."))
        });
    found.filter(|_| fs::metadata(format!("{ROOT}/src/start-screen/install-icons.js")).is_ok())
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % limit
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

struct Made {
    vars: Vec<(&'static str, OsString)>,
    platform: &'static str,
    umask: u32,
}

// `{}` is the folder of the world.
const HOMES: [Option<&[u8]>; 16] = [
    None,
    Some(b""),
    Some(b"home"),
    Some(b"{}/home"),
    Some(b"{}/home"),
    Some(b"{}/home"),
    Some(b"{}/home/"),
    Some(b"{}//x/../home/."),
    Some(b"{}/link-home"),
    Some(b"{}/missing/deeper"),
    Some(b"{}/file"),
    Some(b"{}/h\xff\xc3("),
    Some(b"{}/a b\n"),
    Some(b"{}/dangle"),
    Some(b"{}/loop"),
    Some(b"{}/ro"),
];

const DATAS: [Option<&[u8]>; 16] = [
    None,
    None,
    None,
    Some(b""),
    Some(b"data"),
    Some(b"./data"),
    Some(b"{}/data"),
    Some(b"{}/data"),
    Some(b"{}/data/"),
    Some(b"{}/data/../data2"),
    Some(b"{}/link-data"),
    Some(b"{}/file"),
    Some(b"{}/d\xf0\x28\x8c"),
    Some(b"{}/dangle"),
    Some(b"{}/loop"),
    Some(b"{}/LONG"),
];

const FOLDER_MODES: [u32; 12] = [
    0o755, 0o755, 0o755, 0o755, 0o700, 0o500, 0o555, 0o000, 0o300, 0o600, 0o1777, 0o2775,
];

fn value(written: &[u8], root: &str) -> OsString {
    let long = [b'n'; 300];
    let mut all = Vec::new();
    let mut rest = written;
    if let Some(after) = rest.strip_prefix(b"{}") {
        all.extend_from_slice(root.as_bytes());
        rest = after;
    }
    match rest {
        b"/LONG" => {
            all.push(b'/');
            all.extend_from_slice(&long);
        }
        _ => all.extend_from_slice(rest),
    }
    OsString::from_vec(all)
}

// The folder that the fonts go into, as the variables are read: to know where to put things. None when there is none.
fn target(platform: &str, vars: &[(&str, OsString)]) -> Option<String> {
    let env: Env = vars
        .iter()
        .map(|(n, v)| ((*n).to_owned(), v.to_string_lossy().into_owned()))
        .collect();
    fonts_folder(platform, &env)
}

fn set_old(path: &Path) {
    let file = fs::File::open(path).expect("to set its time");
    file.set_modified(SystemTime::UNIX_EPOCH).expect("its time");
}

// A file with a mode of its own, whatever the umask of this process is.
fn put(path: &str, bytes: &[u8], mode: u32) {
    if fs::write(path, bytes).is_ok() {
        chmod(path, mode);
    }
}

fn folder(path: &str) -> bool {
    let made = fs::create_dir(path).is_ok();
    if made {
        chmod(path, 0o755);
    }
    made
}

fn build(root: &str, seed: u64) -> Made {
    let dice = &mut Dice(seed);
    for _ in 0..4 {
        dice.below(2);
    }
    let platform = dice.pick(&["linux", "linux", "linux", "darwin", "darwin", "freebsd", "win32"]);
    let umask = dice.pick(&[0o022, 0o022, 0o022, 0o000, 0o077, 0o027, 0o002, 0o277, 0o100]);
    let mut vars = Vec::new();
    if let Some(home) = dice.pick(&HOMES) {
        vars.push(("HOME", value(home, root)));
    }
    if let Some(data) = dice.pick(&DATAS) {
        vars.push(("XDG_DATA_HOME", value(data, root)));
    }

    folder(root);
    for name in ["home", "data", "elsewhere", "ro"] {
        if dice.chance(70) {
            folder(&format!("{root}/{name}"));
        }
    }
    put(&format!("{root}/file"), b"a file", 0o644);
    symlink(format!("{root}/home"), format!("{root}/link-home")).expect("a link");
    symlink(format!("{root}/data"), format!("{root}/link-data")).expect("a link");
    symlink(format!("{root}/nowhere"), format!("{root}/dangle")).expect("a link");
    symlink(format!("{root}/loop"), format!("{root}/loop")).expect("a link");

    let mut modes = Vec::new();
    if let Some(wanted) = target(platform, &vars)
        && let Some(below) = wanted.strip_prefix(&format!("{root}/"))
    {
        let mut at = root.to_owned();
        let mut there = true;
        for (depth, name) in below.split('/').enumerate() {
            at = format!("{at}/{name}");
            if fs::symlink_metadata(&at).is_ok() {
                // One of the folders and links above.
                there = fs::metadata(&at).is_ok_and(|m| m.is_dir());
            } else {
                match dice.below(20) {
                    0..=9 => there = folder(&at),
                    10 => {
                        put(&at, b"in the way", 0o644);
                        there = false;
                    }
                    11 => {
                        let other = format!("{root}/elsewhere/{depth}");
                        folder(&format!("{root}/elsewhere"));
                        folder(&other);
                        there = symlink(&other, &at).is_ok();
                    }
                    12 => {
                        symlink(format!("{root}/nowhere"), &at).ok();
                        there = false;
                    }
                    13 => {
                        symlink(&at, &at).ok();
                        there = false;
                    }
                    _ => there = false,
                }
            }
            if !there {
                break;
            }
            if dice.chance(30) {
                modes.push((at.clone(), dice.pick(&FOLDER_MODES)));
            }
        }
        if there {
            fill(root, &format!("{at}/{ICON_FILE}"), dice);
            if dice.chance(5) {
                put(&format!("{at}/{ICON_FILE}.1.000000000000.tmp"), b"left", 0o600);
            }
        }
    }
    if dice.chance(10) {
        modes.push((root.to_owned() + "/ro", 0o500));
        modes.push((root.to_owned() + "/home", dice.pick(&FOLDER_MODES)));
    }
    age(Path::new(root));
    // The deepest first, so that a folder that gets closed is not in the way.
    for (path, mode) in modes.iter().rev() {
        if fs::metadata(path).is_ok() {
            chmod(path, *mode);
        }
    }
    Made { vars, platform, umask }
}

fn fill(root: &str, file: &str, dice: &mut Dice) {
    let other = format!("{root}/other-file");
    let mut same_size = FONT.to_vec();
    same_size[dice.below(FONT.len())] ^= 1;
    let mode = dice.pick(&[0o644, 0o644, 0o600, 0o400, 0o000, 0o755]);
    match dice.below(16) {
        0 => put(file, FONT, mode),
        1 => put(file, &same_size, mode),
        2 => put(file, b"short", mode),
        3 => put(file, &[FONT, b"more"].concat(), mode),
        4 => put(file, b"", mode),
        5 => {
            put(&other, FONT, 0o644);
            symlink(&other, file).ok();
        }
        6 => {
            put(&other, b"keep me", 0o644);
            symlink(&other, file).ok();
        }
        7 => {
            symlink(format!("{root}/nowhere"), file).ok();
        }
        8 => {
            folder(file);
        }
        9 => {
            folder(file);
            put(&format!("{file}/inside"), b"x", 0o644);
        }
        10 => {
            exec::command("mkfifo", &Env::from_process()).arg(file).status().ok();
        }
        11 => {
            UnixListener::bind(file).ok();
        }
        12 => {
            put(&other, b"an older font", 0o644);
            fs::hard_link(&other, file).ok();
        }
        _ => {}
    }
}

// Every file and folder gets the time 0, so that one that was written to shows.
fn age(path: &Path) {
    let Ok(found) = fs::symlink_metadata(path) else { return };
    if found.is_dir() {
        for entry in fs::read_dir(path).expect("a folder") {
            age(&entry.expect("an entry").path());
        }
        set_old(path);
    } else if found.is_file() {
        if found.mode() & 0o400 == 0 {
            chmod(&text_of(path), 0o600);
            set_old(path);
            fs::set_permissions(path, found.permissions()).expect("its mode");
        } else {
            set_old(path);
        }
    }
}

// The names of a world can be U+FFFD, never other bytes: its own paths are text.
fn text_of(path: &Path) -> String {
    path.to_str().expect("a name that is text").to_owned()
}

// One line for each thing under the folder. A folder or file that is closed is opened for the look and closed again.
fn snapshot(root: &str, path: &Path, into: &mut Vec<String>) {
    let found = fs::symlink_metadata(path).expect("there");
    let kind = found.file_type();
    let name = path.to_string_lossy().replace(root, "{}");
    let mode = found.mode() & 0o7777;
    let written = found.mtime() != 0;
    if kind.is_symlink() {
        let to = fs::read_link(path).expect("a link");
        into.push(format!("{name} link to {}", to.to_string_lossy().replace(root, "{}")));
    } else if kind.is_dir() {
        into.push(format!("{name} folder {mode:o} written={written}"));
        fs::set_permissions(path, Permissions::from_mode(0o700)).expect("opened");
        let mut entries: Vec<PathBuf> = fs::read_dir(path)
            .expect("a folder")
            .map(|e| e.expect("an entry").path())
            .collect();
        entries.sort();
        for entry in entries {
            snapshot(root, &entry, into);
        }
        fs::set_permissions(path, found.permissions()).expect("its mode");
    } else if kind.is_file() {
        fs::set_permissions(path, Permissions::from_mode(0o600)).expect("opened");
        let bytes = fs::read(path).expect("a file");
        fs::set_permissions(path, found.permissions()).expect("its mode");
        let holds = if bytes == FONT {
            "the font".to_owned()
        } else {
            format!("{:?}", &bytes[..bytes.len().min(40)]) + &format!(" of {}", bytes.len())
        };
        into.push(format!(
            "{name} file {mode:o} links={} written={written} {holds}",
            found.nlink()
        ));
    } else {
        into.push(format!(
            "{name} other fifo={} socket={} {mode:o}",
            kind.is_fifo(),
            kind.is_socket()
        ));
    }
}

fn clear(path: &Path) {
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        fs::set_permissions(path, Permissions::from_mode(0o700)).ok();
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            clear(&entry.path());
        }
        fs::remove_dir(path).ok();
    } else {
        fs::remove_file(path).ok();
    }
}

// The answer of one side and the tree after it, in a world of the seed made anew.
fn one_side(root: &str, seed: u64, start: impl FnOnce(&Made) -> std::process::Command) -> (String, Vec<String>, Made) {
    clear(Path::new(root));
    let made = build(root, seed);
    let mut command = start(&made);
    for (name, value) in &made.vars {
        command.env(name, value);
    }
    // A relative HOME must not lead into the tree of the tests.
    let output = command.current_dir(root).output();
    let output = output.expect("a side runs");
    let written = String::from_utf8_lossy(&output.stdout).into_owned();
    let answer = written
        .lines()
        .find_map(|line| line.strip_prefix("ANSWER:"))
        .unwrap_or_else(|| panic!("seed {seed}: no answer: {written} {:?}", output.status))
        .replace(root, "{}");
    let mut tree = Vec::new();
    snapshot(root, Path::new(root), &mut tree);
    (answer, tree, made)
}

#[test]
fn random_worlds_are_left_as_node_leaves_them() {
    let Some(node) = node() else { return };
    let number = |name: &str, or: u64| {
        std::env::var(name)
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(or)
    };
    let (first, count) = (number("KSI_SEED", 1), number("KSI_WORLDS", 150));
    let base = World::new();
    let root = base.path("w");
    let itself = std::env::current_exe().expect("this program");
    // What neither side needs, and no HOME and no XDG_DATA_HOME of who runs the tests.
    let mut plain = Env::new();
    if let Ok(path) = std::env::var("PATH") {
        plain.insert("PATH".to_owned(), path);
    }
    let (mut differ, mut wrote) = (Vec::new(), 0);
    for seed in first..first + count {
        let (node_answer, node_tree, _) = one_side(&root, seed, |made| {
            let mut command = exec::command(&node, &plain);
            command
                .arg(format!(
                    "{}/src/install_icons/tests/beside.mjs",
                    env!("CARGO_MANIFEST_DIR")
                ))
                .args([made.platform, &made.umask.to_string()]);
            command
        });
        let (answer, tree, made) = one_side(&root, seed, |made| {
            let mut env = plain.clone();
            env.insert(CHILD.to_owned(), format!("{}:{}", made.platform, made.umask));
            let mut command = exec::command(&itself.to_string_lossy(), &env);
            command.args(["install_icons::tests::beside::child", "--exact", "--nocapture"]);
            command
        });
        wrote += u64::from(answer != "null");
        if (&answer, &tree) != (&node_answer, &node_tree) {
            println!("seed {seed}, {} umask {:o}, {:?}", made.platform, made.umask, made.vars);
            println!("node {node_answer}\n  {}", node_tree.join("\n  "));
            println!("rust {answer}\n  {}", tree.join("\n  "));
            differ.push(seed);
        }
        clear(Path::new(&root));
        if differ.len() >= 3 {
            break;
        }
    }
    println!("{count} worlds from seed {first}: the font written in {wrote}");
    assert!(differ.is_empty(), "worlds that differ: {differ:?}");
}
