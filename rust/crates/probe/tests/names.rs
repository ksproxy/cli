//! Facts about file names on this machine: how one folder answers to several spellings.

use std::os::unix::fs::MetadataExt;

fn show(path: &str) {
    match std::fs::symlink_metadata(path) {
        Ok(m) => println!("{path:?}: dev {} ino {} link {}", m.dev(), m.ino(), m.is_symlink()),
        Err(e) => println!("{path:?}: {e}"),
    }
    println!(
        "  real {:?} read {:?} list {:?}",
        std::fs::canonicalize(path).ok(),
        std::fs::read_to_string(path).ok(),
        std::fs::read_dir(path).ok().map(|d| d.count())
    );
}

#[test]
fn names() {
    let mut top: Vec<String> = std::fs::read_dir("/")
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    top.sort();
    println!("{top:?}");
    let home = std::env::var("HOME").unwrap();
    let base = format!("{home}/probe-names");
    std::fs::create_dir_all(format!("{base}/inner")).unwrap();
    std::fs::write(format!("{base}/inner/a.txt"), "content of a").unwrap();
    std::os::unix::fs::symlink("/.nofollow/Users", format!("{base}/link")).unwrap();
    std::os::unix::fs::symlink("../../.nofollow/Users", format!("{base}/link2")).unwrap();
    let inner = std::fs::metadata(format!("{base}/inner")).unwrap();
    let file = std::fs::metadata(format!("{base}/inner/a.txt")).unwrap();
    for path in [
        "/".to_owned(),
        "/System".to_owned(),
        "/System/Volumes".to_owned(),
        "/System/Volumes/Data".to_owned(),
        "/Users/..".to_owned(),
        "/System/Volumes/Data/..".to_owned(),
        "/System/Volumes/Data/Users/..".to_owned(),
        "/System/Volumes/Data/private/..".to_owned(),
        "/System/Volumes/Data/private/tmp/..".to_owned(),
        "/System/Volumes/Data/private/tmp/../..".to_owned(),
        "/System/Volumes/Data/Library/..".to_owned(),
        "/System/Volumes/Data/usr".to_owned(),
        "/usr".to_owned(),
        "/System/Volumes/Data/usr/local/..".to_owned(),
        "/System/Volumes/Data/Volumes/..".to_owned(),
        "/System/Volumes/Data/home/..".to_owned(),
        "/System/Volumes/Data/dev".to_owned(),
        "/System/Volumes/Data/.nofollow/Users".to_owned(),
        "/System/Volumes/Data/.vol".to_owned(),
        "//.nofollow/Users".to_owned(),
        "/./.nofollow/Users".to_owned(),
        "/Users/../.nofollow/Users".to_owned(),
        "/Users/../.vol/".to_owned() + &format!("{}/2/Users", inner.dev()),
        format!("//.vol/{}/2/Users", inner.dev()),
        format!("/.nofollow/.vol/{}/2/Users", inner.dev()),
        "/.nofollow/dev/fd".to_owned(),
        "/.nofollow/..".to_owned(),
        "/.nofollow/../Users".to_owned(),
        format!("/.vol/{}/2/..", inner.dev()),
        format!("/.vol/{}/{}/..", inner.dev(), inner.ino()),
        format!("{base}/link"),
        format!("{base}/link/"),
        format!("{base}/link2/"),
        "/usr/share/firmlinks".to_owned(),
    ] {
        show(&path);
    }
    std::fs::write(
        format!("{base}/p.plist"),
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><string>content of p</string></plist>",
    )
    .unwrap();
    let plist = std::fs::metadata(format!("{base}/p.plist")).unwrap();
    for path in [
        format!("{base}/p.plist"),
        format!("/.file/id=6571367.2{base}/p.plist"),
        format!("/.file/id=6571367.{}", plist.ino()),
        format!("file:///.file/id=6571367.{}", plist.ino()),
        format!("/.nofollow{base}/p.plist"),
    ] {
        let out = std::process::Command::new("plutil").arg("-p").arg(&path).output();
        println!("plutil {path}: {out:?}");
    }
    for e in std::fs::read_dir("/Volumes").unwrap() {
        show(&e.unwrap().path().to_string_lossy());
    }
    let cat = std::process::Command::new("/bin/cat")
        .arg(format!("/.nofollow{base}/inner/a.txt"))
        .arg(format!("/.resolve/1{base}/inner/a.txt"))
        .arg(format!("/.vol/{}/{}", file.dev(), file.ino()))
        .output();
    println!("{cat:?}");
    let script = "const fs=require('fs');for(const p of process.argv.slice(1)){let s='',r='',n='',t='';try{s=fs.lstatSync(p,{bigint:true});s=s.dev+' '+s.ino}catch(e){s=e.code}try{r=fs.realpathSync(p)}catch(e){r=e.code}try{n=fs.realpathSync.native(p)}catch(e){n=e.code}try{t=fs.readFileSync(p,'utf8')}catch(e){t=e.code}console.log([process.version,p,s,r,n,t].join(' | '))}";
    let out = std::process::Command::new("node")
        .args(["-e", script])
        .arg(format!("/.nofollow{base}/inner"))
        .arg(format!("/.nofollow{base}/inner/a.txt"))
        .arg(format!("/.resolve/1{base}/inner/a.txt"))
        .arg(format!("/.vol/{}/{}", inner.dev(), inner.ino()))
        .arg(format!("/.vol/{}/{}/a.txt", inner.dev(), inner.ino()))
        .arg(format!("/.vol/{}/{}", file.dev(), file.ino()))
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&out.stdout));
    let version = std::process::Command::new("sw_vers").output().unwrap();
    println!("{}", String::from_utf8_lossy(&version.stdout));
    std::fs::remove_dir_all(&base).unwrap();
    panic!("the facts above are the result");
}
