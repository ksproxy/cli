//! Facts about file names on this machine: how one folder answers to several spellings.

use std::os::unix::fs::MetadataExt;

fn show(path: &str) {
    match std::fs::symlink_metadata(path) {
        Ok(m) => println!("{path:?}: dev {} ino {} link {}", m.dev(), m.ino(), m.is_symlink()),
        Err(e) => println!("{path:?}: {e}"),
    }
    println!("  real {:?}", std::fs::canonicalize(path).ok());
}

#[test]
fn names() {
    for path in [
        "/",
        "/System/Volumes/Data",
        "/system/volumes/DATA",
        "/Users",
        "/users",
        "/System/Volumes/Data/Users",
        "/dev",
        "/DEV",
        "/dev/fd",
        "/DEV/fd",
        "/dev/FD",
        "/tmp",
        "/TMP",
        "/private/tmp",
        "/System/Volumes/Data/private/tmp",
    ] {
        show(path);
    }
    let base = std::env::temp_dir().join("Probe-kés-ſtraße");
    std::fs::create_dir_all(&base).unwrap();
    let at = base.to_string_lossy().into_owned();
    show(&at);
    for (from, to) in [
        ("Probe", "pROBE"),
        ("é", "e\u{301}"),
        ("k", "\u{212a}"),
        ("s-", "\u{17f}-"),
        ("ß", "ss"),
        ("P", "P\u{200c}"),
    ] {
        show(&at.replace(from, to));
    }
    show(&format!("/System/Volumes/Data{at}"));
    std::fs::remove_dir_all(&base).unwrap();
    let script = "const fs=require('fs');for(const p of ['/users','/System/Volumes/Data/Users','/System/Volumes/Data/private/tmp','/TMP']){const s=fs.lstatSync(p,{bigint:true});console.log(process.version,p,String(s.dev),String(s.ino),fs.realpathSync(p),fs.realpathSync.native(p))}";
    let out = std::process::Command::new("node").args(["-e", script]).output();
    println!("{out:?}");
    panic!("the facts above are the result");
}
