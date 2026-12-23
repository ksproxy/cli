//! Facts about file names on this machine: how one folder answers to several spellings.

use std::os::unix::fs::MetadataExt;

fn show(path: &str) {
    match std::fs::symlink_metadata(path) {
        Ok(m) => println!(
            "{path:?}: dev {} ino {} link {}",
            m.dev(),
            m.ino(),
            m.is_symlink()
        ),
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
    let inner = std::fs::metadata(format!("{base}/inner")).unwrap();
    let file = std::fs::metadata(format!("{base}/inner/a.txt")).unwrap();
    for path in [
        format!("{base}/inner"),
        format!("{base}/inner/a.txt"),
        "/.vol".to_owned(),
        format!("/.vol/{}", inner.dev()),
        format!("/.vol/{}/{}", inner.dev(), inner.ino()),
        format!("/.vol/{}/{}/a.txt", inner.dev(), inner.ino()),
        format!("/.vol/{}/{}", file.dev(), file.ino()),
        format!("/.vol/{}/2", inner.dev()),
        format!("/.vol/{}/2{base}/inner/a.txt", inner.dev()),
        format!("/.VOL/{}/{}", inner.dev(), inner.ino()),
        "/.nofollow".to_owned(),
        "/.nofollow/".to_owned(),
        format!("/.nofollow{base}/inner"),
        format!("/.nofollow{base}/inner/a.txt"),
        format!("/.nofollow/.nofollow{base}/inner/a.txt"),
        format!("/.NoFollow{base}/inner/a.txt"),
        "/.resolve".to_owned(),
        "/.resolve/0".to_owned(),
        format!("/.resolve/0{base}/inner/a.txt"),
        format!("/.resolve/1{base}/inner/a.txt"),
        format!("/.resolve/2{base}/inner/a.txt"),
        format!("/.resolve/4{base}/inner/a.txt"),
        format!("/.resolve/8{base}/inner/a.txt"),
        format!("/.file{base}/inner/a.txt"),
        format!("/.fsid{base}/inner/a.txt"),
        "/Volumes".to_owned(),
        "/net".to_owned(),
        "/home".to_owned(),
        "/System/Volumes/Data/home".to_owned(),
        format!("/private/../{}", &base[1..]),
    ] {
        show(&path);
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
