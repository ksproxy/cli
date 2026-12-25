//! test/install-icons.test.js, case by case. Every home here is a folder of the test, and no test reads `HOME` or
//! `XDG_DATA_HOME` of this process: each gives an environment of its own. The two cases that set a umask are those of
//! crates/ksproxy/tests/icons_install.rs, with the program; the runs beside Node are in beside.rs.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use ksp_base::{Env, answers, exec};
use serde_json::{Value, json};

use super::*;

mod beside;

const BYTES: &[u8] = b"a made-up font";

struct World {
    home: String,
    env: Env,
}

impl World {
    fn new() -> World {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let at = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("ksp-font-{}-{at}", tmp_names::tag()));
        remove(&home);
        fs::create_dir(&home).expect("the folder");
        let home = text(&home.canonicalize().expect("a real path"));
        let env = env_of(&[("HOME", &home)]);
        World { home, env }
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.home)
    }

    fn linux(&self) -> String {
        self.path(".local/share/fonts/ksproxy-icons.ttf")
    }

    fn folder(&self) -> String {
        self.path(".local/share/fonts")
    }

    fn install(&self, bytes: &[u8]) -> Option<String> {
        install(&self.env, "linux", bytes)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        remove(Path::new(&self.home));
    }
}

fn remove(path: &Path) {
    fs::remove_dir_all(path).ok();
}

fn env_of(pairs: &[(&str, &str)]) -> Env {
    pairs.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect()
}

fn text(path: &Path) -> String {
    path.to_str().expect("text").to_owned()
}

// Every path under the folder, as `readdirSync(dir, { recursive: true }).sort()` gives them.
fn listing(folder: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut open = vec![PathBuf::from(folder)];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).expect("a folder") {
            let entry = entry.expect("an entry");
            if entry.file_type().expect("a type").is_dir() {
                open.push(entry.path());
            }
            all.push(text(entry.path().strip_prefix(folder).expect("in it")));
        }
    }
    all.sort();
    all
}

fn mode(path: &str) -> u32 {
    fs::metadata(path).expect("there").mode() & 0o777
}

fn chmod(path: &str, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).expect("chmod");
}

#[test]
fn the_name_of_the_file_and_the_bytes_of_the_font_of_ksproxy() {
    assert_eq!(ICON_FILE, "ksproxy-icons.ttf");
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/start-screen/icons.ttf");
    assert_eq!(FONT, fs::read(source).expect("the font"));
    // By default: what `install_icons` writes.
    let world = World::new();
    let file = install_icons(&world.env, "linux").expect("written");
    assert_eq!(file, world.linux());
    assert_eq!(fs::read(file).expect("the file"), FONT);
    answers::check("start-screen.install-icons", "iconBytes", |_| {
        Ok(answers::from_bytes(FONT))
    });
}

#[test]
fn macos_library_fonts_also_with_xdg_data_home_set() {
    let mut world = World::new();
    let data = world.path("data");
    world.env.insert("XDG_DATA_HOME".to_owned(), data);
    let file = world.path("Library/Fonts/ksproxy-icons.ttf");
    assert_eq!(install(&world.env, "darwin", BYTES), Some(file.clone()));
    assert_eq!(fs::read(file).expect("the file"), BYTES);
}

#[test]
fn linux_local_share_fonts_or_an_absolute_xdg_data_home() {
    let plain = World::new();
    assert_eq!(plain.install(BYTES), Some(plain.linux()));
    let mut xdg = World::new();
    let data = xdg.path("data");
    xdg.env.insert("XDG_DATA_HOME".to_owned(), data.clone());
    assert_eq!(xdg.install(BYTES), Some(format!("{data}/fonts/ksproxy-icons.ttf")));
    for value in ["", "data", "./data"] {
        let mut w = World::new();
        w.env.insert("XDG_DATA_HOME".to_owned(), value.to_owned());
        assert_eq!(w.install(BYTES), Some(w.linux()), "{value}");
    }
}

#[test]
fn a_folder_that_exists_keeps_its_mode() {
    let world = World::new();
    fs::create_dir_all(world.folder()).expect("the folder");
    chmod(&world.folder(), 0o700);
    assert_eq!(world.install(BYTES), Some(world.linux()));
    assert_eq!(mode(&world.folder()), 0o700);
}

#[test]
fn another_platform_nothing_is_done() {
    for platform in ["win32", "freebsd"] {
        let world = World::new();
        assert_eq!(install(&world.env, platform, BYTES), None);
        assert_eq!(fonts_folder(platform, &world.env), None);
        assert!(listing(&world.home).is_empty());
        assert_eq!(world.install(BYTES), Some(world.linux()));
    }
}

#[test]
fn no_home_nothing_is_done_but_an_absolute_xdg_data_home_needs_none() {
    for env in [env_of(&[]), env_of(&[("HOME", "")]), env_of(&[("HOME", "home")])] {
        assert_eq!(fonts_folder("darwin", &env), None);
        assert_eq!(fonts_folder("linux", &env), None);
        assert_eq!(install(&env, "linux", BYTES), None);
        assert_eq!(install(&env, "darwin", BYTES), None);
    }
    let env = env_of(&[("XDG_DATA_HOME", "/data")]);
    assert_eq!(fonts_folder("linux", &env), Some("/data/fonts".to_owned()));
    answers::check("start-screen.install-icons", "fontsFolder", |a| {
        let env = a[1].as_object().ok_or("no environment")?;
        let env: Env = env
            .iter()
            .map(|(n, v)| (n.clone(), v.as_str().unwrap_or_default().to_owned()))
            .collect();
        let platform = a[0].as_str().ok_or("no platform")?;
        Ok(fonts_folder(platform, &env).map_or(Value::Null, |f| json!(f)))
    });
}

#[test]
fn already_there_with_the_same_bytes_not_written_again() {
    let world = World::new();
    assert_eq!(world.install(BYTES), Some(world.linux()));
    let before = fs::metadata(world.linux()).expect("there");
    let old = fs::File::options().write(true).open(world.linux()).expect("open");
    old.set_modified(SystemTime::UNIX_EPOCH).expect("its time");
    assert_eq!(world.install(BYTES), None);
    let after = fs::metadata(world.linux()).expect("there");
    assert_eq!(after.modified().expect("a time"), SystemTime::UNIX_EPOCH);
    assert_eq!(after.ino(), before.ino());
    assert_eq!(Duration::from_secs(after.mtime().unsigned_abs()), Duration::ZERO);
}

#[test]
fn a_file_of_that_name_with_other_bytes_is_replaced() {
    let world = World::new();
    world.install(b"an older font");
    assert_eq!(world.install(BYTES), Some(world.linux()));
    assert_eq!(fs::read(world.linux()).expect("the file"), BYTES);
}

#[test]
fn a_symlink_at_the_target_and_a_folder_there_stay_as_they_are() {
    for make in ["link to a file", "link to nothing", "folder"] {
        let world = World::new();
        let file = world.linux();
        fs::create_dir_all(world.folder()).expect("the folder");
        match make {
            "link to a file" => {
                fs::write(world.path("other"), "keep me").expect("a file");
                symlink(world.path("other"), &file).expect("a link");
            }
            "link to nothing" => symlink(world.path("gone"), &file).expect("a link"),
            _ => fs::create_dir(&file).expect("a folder"),
        }
        let was = listing(&world.home);
        let link = fs::read_link(&file).ok();
        assert_eq!(world.install(BYTES), None, "{make}");
        assert_eq!(listing(&world.home), was, "{make}");
        assert_eq!(fs::read_link(&file).ok(), link, "{make}");
        if make == "link to a file" {
            assert_eq!(fs::read(world.path("other")).expect("kept"), b"keep me");
        }
        // The same world with nothing there is written.
        match make {
            "folder" => fs::remove_dir(&file).expect("removed"),
            _ => fs::remove_file(&file).expect("removed"),
        }
        assert_eq!(world.install(BYTES), Some(file));
    }
}

#[test]
fn a_fonts_folder_that_cannot_be_made_nothing_is_said() {
    let world = World::new();
    fs::write(world.path(".local"), "a file where the folder would be").expect("a file");
    assert_eq!(world.install(BYTES), None);
    assert_eq!(listing(&world.home), [".local"]);
    fs::remove_file(world.path(".local")).expect("removed");
    assert_eq!(world.install(BYTES), Some(world.linux()));
}

#[test]
fn a_fonts_folder_that_cannot_be_written_no_temporary_file_is_left() {
    let world = World::new();
    if fs::metadata(&world.home).expect("there").uid() == 0 {
        return;
    }
    fs::create_dir_all(world.folder()).expect("the folder");
    chmod(&world.folder(), 0o500);
    let answer = world.install(BYTES);
    let inside = listing(&world.folder());
    chmod(&world.folder(), 0o700);
    assert_eq!(answer, None);
    assert!(inside.is_empty());
    assert_eq!(world.install(BYTES), Some(world.linux()));
}

#[test]
fn a_rename_that_fails_leaves_no_temporary_file() {
    let world = World::new();
    let target = world.path("taken");
    fs::create_dir_all(format!("{target}/kept")).expect("a folder that is not empty");
    let temporary = world.path("new.tmp");
    let written = write_through(&temporary, &target, |out| out.write_all(BYTES));
    assert!(written.is_err());
    assert_eq!(listing(&world.home), ["taken", "taken/kept"]);
}

#[test]
fn bytes_that_cannot_be_written_nothing_is_left() {
    // Node's case is a font that cannot be read; the one here is in the program, so the write fails in its place.
    let world = World::new();
    let temporary = world.path("new.tmp");
    let written = write_through(&temporary, &world.path("font"), |_| Err(io::Error::other("no font")));
    assert!(written.is_err());
    assert!(listing(&world.home).is_empty());
}

#[test]
fn the_temporary_file_is_opened_new() {
    let world = World::new();
    let victim = world.path("victim");
    fs::write(&victim, "keep me").expect("a file");
    fs::create_dir_all(world.folder()).expect("the folder");
    let planted = temporary_name(&world.linux()).expect("a name");
    symlink(&victim, &planted).expect("a link");
    let written = write_through(&planted, &world.linux(), |out| out.write_all(BYTES));
    assert_eq!(written.map_err(|e| e.kind()), Err(io::ErrorKind::AlreadyExists));
    assert_eq!(fs::read(&victim).expect("kept"), b"keep me");
    assert_eq!(fs::read_link(&planted).ok(), Some(PathBuf::from(victim)));
    assert!(!Path::new(&world.linux()).exists());
}

#[test]
fn a_write_that_fails_halfway_leaves_no_temporary_file() {
    let world = World::new();
    let temporary = world.path("new.tmp");
    let written = write_through(&temporary, &world.path("font"), |out| {
        out.write_all(&BYTES[..1])?;
        Err(io::Error::from(io::ErrorKind::StorageFull))
    });
    assert_eq!(written.map_err(|e| e.kind()), Err(io::ErrorKind::StorageFull));
    assert!(listing(&world.home).is_empty());
}

#[test]
fn the_temporary_file_has_mode_0644_or_less_from_the_start() {
    let world = World::new();
    let temporary = world.path("new.tmp");
    let mut at_open = 0;
    write_through(&temporary, &world.path("font"), |out| {
        at_open = mode(&temporary);
        out.write_all(BYTES)
    })
    .expect("written");
    assert_eq!(at_open & !0o644, 0, "{at_open:o}");
    assert_ne!(at_open, 0);
    assert_eq!(mode(&world.path("font")), 0o644);
}

#[test]
fn each_write_has_a_temporary_name_of_its_own() {
    let [one, two] = [(), ()].map(|()| temporary_name("/x/ksproxy-icons.ttf").expect("a name"));
    assert_ne!(one, two);
    let start = format!("/x/ksproxy-icons.ttf.{}.", std::process::id());
    let random = one
        .strip_prefix(&start)
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .expect("its form");
    assert_eq!(random.len(), 12);
    assert!(random.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
}

#[test]
fn a_fifo_at_the_target_stays_and_is_not_read() {
    let world = World::new();
    fs::create_dir_all(world.folder()).expect("the folder");
    let made = exec::command("mkfifo", &Env::from_process())
        .arg(world.linux())
        .status();
    assert!(made.expect("mkfifo").success());
    assert_eq!(world.install(BYTES), None);
    assert!(
        fs::symlink_metadata(world.linux())
            .expect("there")
            .file_type()
            .is_fifo()
    );
    fs::remove_file(world.linux()).expect("removed");
    assert_eq!(world.install(BYTES), Some(world.linux()));
}

#[test]
fn a_file_of_another_size_is_replaced_without_being_read() {
    let world = World::new();
    assert_eq!(world.install(b"short"), Some(world.linux()));
    // A file that cannot be read: it is replaced all the same, which shows that it was not read.
    chmod(&world.linux(), 0o000);
    assert_eq!(world.install(BYTES), Some(world.linux()));
    assert_eq!(fs::read(world.linux()).expect("the file"), BYTES);
}

#[test]
fn a_file_of_the_same_size_with_other_bytes_is_replaced() {
    let world = World::new();
    world.install(&[1; BYTES.len()]);
    assert_eq!(world.install(BYTES), Some(world.linux()));
    assert_eq!(fs::read(world.linux()).expect("the file"), BYTES);
}

// In /proc a folder is "not there" although the one above it is: without the stop for that the steps never end, and
// `start -i` would hang before its screen. The call runs in a thread of its own, so that a hang fails the test.
#[cfg(target_os = "linux")]
#[test]
fn a_home_in_proc_ends_with_nothing() {
    let made = fs::create_dir("/proc/.local");
    assert_eq!(made.map_err(|e| e.kind()), Err(io::ErrorKind::NotFound));
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(install(&env_of(&[("HOME", "/proc")]), "linux", BYTES)));
    assert_eq!(answer.recv_timeout(Duration::from_secs(5)), Ok(None), "no end");
}
