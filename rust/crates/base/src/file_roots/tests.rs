mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use super::*;
use crate::answers::{self, is_undefined};
use crate::local_folder::FOLDER_HOLDS_PROTECTED;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn env_of(value: &Value) -> Env {
    value
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(_, v)| !is_undefined(v))
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn file_roots_refusal_answers_as_node() {
    answers::check("kinds.engines.file-roots", "fileRootsRefusal", |a| {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let options = a.get(3).unwrap_or(&Value::Null);
        let protected = (options["protectedProblem"] != true && options["protectedList"].is_array())
            .then(|| strings(&options["protectedList"]));
        let got = file_roots_refusal(
            &text(&a[0]),
            &text(&a[1]),
            &strings(&a[2]),
            protected.as_deref(),
            &env_of(&options["env"]),
            "linux",
        );
        Ok(got.map_or(Value::Null, |p| json!({"reason": p.reason, "short": p.short})))
    });
}

const FLAG: &str = "--from-file";

/// A folder of its own for one test, by its real path, with a data folder and the state and config folders.
struct Base(String);

impl Base {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ksp-roots-{}-{name}", tmp_names::tag()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(dir.join("data")).unwrap();
        Base(fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned())
    }

    fn at(&self, rest: &str) -> String {
        format!("{}/data/{rest}", self.0)
    }

    fn folder(&self, rest: &str) {
        fs::create_dir_all(self.at(rest)).unwrap();
    }

    fn file(&self, rest: &str) {
        fs::write(self.at(rest), "x\n").unwrap();
    }

    fn link(&self, target: &str, rest: &str) {
        symlink(target, self.at(rest)).unwrap();
    }

    fn env(&self) -> Env {
        Env::from([
            ("KSPROXY_STATE_DIR".into(), format!("{}/st", self.0)),
            ("KSPROXY_CONFIG_DIR".into(), format!("{}/cfg", self.0)),
        ])
    }

    fn check_with(&self, given: &str, roots: &[String], protected: Option<&[String]>) -> Option<(String, String)> {
        file_roots_refusal(FLAG, given, roots, protected, &self.env(), "linux").map(|p| (p.short, p.reason))
    }

    fn check(&self, given: &str, roots: &[String]) -> Option<String> {
        self.check_with(given, roots, Some(&[])).map(|(short, _)| short)
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        // `remove_dir_all` keeps a descriptor for each level, and the tree of one test is deeper than a low limit of
        // open files allows: `rm` takes that away.
        if fs::remove_dir_all(&self.0).is_err() {
            let mut remove = crate::exec::command("rm", &crate::Env::from_process());
            crate::started::spawn_alone(|| remove.arg("-rf").arg(&self.0).status()).ok();
        }
    }
}

const OUTSIDE: &str = "--from-file: outside fileRoots";
const NOT_ABSOLUTE: &str = "--from-file: not an absolute path";
const NEITHER: &str = "--from-file: not a file or folder";
const LINKED: &str = "--from-file: link in folder";
const UNUSABLE: &str = "--from-file: unusable fileRoots";

fn short(text: &str) -> Option<String> {
    Some(text.into())
}

fn secret(name: &str) -> Option<(String, String)> {
    Some((
        "--from-file: secret-looking name".into(),
        format!("--from-file is refused: {name} looks like a file that holds secrets"),
    ))
}

fn unusable(problem: &str) -> Option<(String, String)> {
    Some((
        UNUSABLE.into(),
        format!("--from-file is refused: the fileRoots folder that holds this path cannot be used: {problem}"),
    ))
}

#[test]
fn no_roots_then_the_protected_files_then_the_form_of_the_path_come_first() {
    let base = Base::new("first");
    base.folder("root/sub/deep");
    base.file("root/app.properties");
    base.file("root/sub/deep/c.txt");
    let file = base.at("root/app.properties");
    assert_eq!(
        file_roots_refusal("--from_file", &file, &[], Some(&[]), &base.env(), "linux"),
        Some(Problem {
            reason: "--from_file is refused because this target has no fileRoots configured".into(),
            short: "no fileRoots".into()
        })
    );
    let roots = [base.at("root")];
    let unknown = Some("--from-file: protection unknown".to_owned());
    assert_eq!(base.check_with(&file, &roots, None).map(|p| p.0), unknown);
    assert_eq!(base.check_with("x", &roots, None).map(|p| p.0), unknown);
    assert_eq!(base.check("x", &[]), short("no fileRoots"));
    for given in [
        "app.properties",
        "./app.properties",
        "sub/../app.properties",
        "..",
        "nope-ks/x.txt",
    ] {
        assert_eq!(base.check(given, &roots), short(NOT_ABSOLUTE), "{given}");
    }
    let root = base.at("root");
    for given in [
        format!("{root}/sub/.."),
        format!("{root}/sub/../app.properties"),
        format!("{root}/../other/x.txt"),
    ] {
        assert_eq!(base.check(&given, &roots), short(NOT_ABSOLUTE), "{given}");
    }
    for given in [
        &file,
        &base.at("root/sub"),
        &root,
        &format!("{root}/"),
        &base.at("root/sub/deep/c.txt"),
    ] {
        assert_eq!(base.check(given, &roots), None, "{given}");
    }
    let missing = base.at("root/nope.txt");
    assert_eq!(
        base.check_with(&missing, &roots, Some(&[])),
        Some((
            "--from-file: not found".into(),
            format!("--from-file path does not exist: {missing}")
        ))
    );
    for given in ["/dev/null", "/proc/self/fd/0", "/sys"] {
        assert_eq!(
            base.check(given, &roots),
            short("--from-file: /proc, /dev or /sys"),
            "{given}"
        );
    }
    // A part that only holds two dots among other characters is a name.
    base.folder("root/..data");
    base.file("root/..data/a..b");
    assert_eq!(base.check(&base.at("root/..data/a..b"), &roots), None);
    assert_eq!(base.check(&base.at("root/..data"), &roots), None);
}

#[test]
fn a_path_outside_every_root_and_links_are_judged_by_the_real_path() {
    let base = Base::new("links");
    base.folder("root/in");
    base.folder("root/out");
    base.folder("root-more");
    base.folder("other");
    base.folder("a/sub");
    base.folder("outside/deep/dir");
    base.file("root/real.txt");
    base.file("root-more/y.txt");
    base.file("other/x.txt");
    base.file("away.txt");
    base.link(&base.at("root/real.txt"), "root/in/inner.txt");
    base.link(&base.at("away.txt"), "root/out/leak.txt");
    base.link(&base.at("root"), "rootlink");
    base.link(&base.at("gone.txt"), "root/in/dangling.txt");
    base.link(&base.at("outside/deep/dir"), "a/sub/lnk");
    let roots = [base.at("root")];
    for given in [
        base.at("other/x.txt"),
        base.at(""),
        base.at("root-more/y.txt"),
        base.at("a/sub/lnk"),
    ] {
        assert_eq!(base.check(&given, &roots), short(OUTSIDE), "{given}");
    }
    assert_eq!(
        base.check(&format!("{}/../..", base.at("a/sub/lnk")), &roots),
        short(NOT_ABSOLUTE)
    );
    assert_eq!(base.check(&base.at("root/in/inner.txt"), &roots), None);
    assert_eq!(base.check(&base.at("root/out/leak.txt"), &roots), short(OUTSIDE));
    let linked = [base.at("rootlink")];
    assert_eq!(base.check(&base.at("root/real.txt"), &linked), None);
    assert_eq!(base.check(&base.at("rootlink/real.txt"), &linked), None);
    assert_eq!(base.check(&base.at("rootlink/real.txt"), &roots), None);
    assert_eq!(
        base.check(&base.at("root/in/dangling.txt"), &roots),
        short("--from-file: not found")
    );
    let two = [base.at("other"), base.at("root")];
    assert_eq!(base.check(&base.at("root/real.txt"), &two), None);
    assert_eq!(base.check(&base.at("other/x.txt"), &two), None);
    assert_eq!(
        base.check(&base.at("root/real.txt"), &[base.at("nowhere")]),
        short(OUTSIDE)
    );
    assert_eq!(
        base.check(&base.at("root/real.txt"), &[base.at("nowhere"), base.at("root")]),
        None
    );
}

#[test]
fn a_root_that_the_folder_rule_refuses_holds_nothing_that_may_be_sent() {
    let base = Base::new("unusable");
    base.folder("root/sub");
    base.folder("other");
    base.file("root/app.properties");
    base.file("root/sub/b.txt");
    base.file("other/x.txt");
    let file = base.at("root/app.properties");
    let check = |given: &str, roots: &[String], protected: &[String]| base.check_with(given, roots, Some(protected));
    let broad = "folder is too broad: pick a project folder, not /";
    assert_eq!(check(&file, &["/".into()], &[]), unusable(broad));
    assert_eq!(check(&file, &["/".into(), base.at("root")], &[]), None);
    // ksproxy's own folders
    let own = format!("{}/st/files", base.0);
    fs::create_dir_all(&own).unwrap();
    fs::write(format!("{own}/f.txt"), "f\n").unwrap();
    let overlaps = "folder overlaps ksproxy's own files";
    assert_eq!(
        check(&format!("{own}/f.txt"), std::slice::from_ref(&own), &[]),
        unusable(overlaps)
    );
    // A root that holds a protected file, by its name or by a link to it.
    let kept = [base.at("root/sub/b.txt")];
    let holds = unusable(FOLDER_HOLDS_PROTECTED);
    let root = [base.at("root")];
    assert_eq!(check(&file, &root, &kept), holds);
    base.link(&base.at("root/sub/b.txt"), "kept-link");
    assert_eq!(check(&file, &root, &[base.at("kept-link")]), holds);
    assert_eq!(check(&file, &root, &[base.at("other/x.txt")]), None);
    // The outer root holds a protected file, so only the inner one may be used, in either order.
    let kept = [base.at("other/x.txt")];
    let outer = base.at("");
    assert_eq!(check(&file, std::slice::from_ref(&outer), &kept), holds);
    assert_eq!(check(&file, &[outer.clone(), base.at("root")], &kept), None);
    assert_eq!(check(&file, &[base.at("root"), outer.clone()], &kept), None);
    assert_eq!(check(&kept[0], &[outer, base.at("root")], &kept), holds);
}

fn fifo(path: &str) {
    let name = std::ffi::CString::new(path).unwrap();
    // SAFETY: the name is a NUL-terminated string that lives over the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

#[test]
fn only_a_regular_file_or_a_folder_without_links_directly_in_it_may_be_named() {
    let base = Base::new("odd");
    base.folder("odd");
    fifo(&base.at("odd/pipe"));
    let roots = [base.at("")];
    assert_eq!(base.check(&base.at("odd/pipe"), &roots), short(NEITHER));
    // A socket path is short, so it lies in a folder of its own near the root.
    let near = format!("/tmp/ksp-roots-{}", tmp_names::tag());
    fs::create_dir_all(&near).unwrap();
    let socket = format!("{near}/s");
    let listener = UnixListener::bind(&socket).unwrap();
    assert_eq!(base.check(&socket, std::slice::from_ref(&near)), short(NEITHER));
    drop(listener);
    fs::remove_dir_all(&near).unwrap();

    base.folder("flat/nested/deeper");
    base.folder("linked");
    base.folder("dirlinked");
    base.file("flat/a.txt");
    base.file("linked/a.txt");
    base.link(&base.at("flat/a.txt"), "flat/nested/deeper/l.txt");
    base.link(&base.at("flat/a.txt"), "flat/nested/l2.txt");
    base.link(&base.at("linked/a.txt"), "linked/b.txt");
    base.link(&base.at("flat"), "dirlinked/sub");
    assert_eq!(base.check(&base.at("flat"), &roots), None);
    for folder in ["flat/nested/deeper", "flat/nested", "linked", "dirlinked"] {
        assert_eq!(base.check(&base.at(folder), &roots), short(LINKED), "{folder}");
    }
    assert_eq!(base.check(&base.at("linked/a.txt"), &roots), None);
    assert_eq!(base.check(&base.at("linked"), &[base.at("linked")]), short(LINKED));
}

#[test]
fn a_folder_that_cannot_be_listed_is_neither() {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let base = Base::new("unlisted");
    base.folder("locked");
    base.file("locked/a.txt");
    fs::set_permissions(base.at("locked"), fs::Permissions::from_mode(0o300)).unwrap();
    let got = base.check(&base.at("locked"), &[base.at("")]);
    fs::set_permissions(base.at("locked"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(got, short(NEITHER));
}

#[test]
fn a_secret_looking_name_below_the_root_or_in_a_folder_that_is_sent_is_refused() {
    let base = Base::new("secrets");
    for folder in [
        "root/.ssh",
        "root/plain/.aws",
        "root/holds",
        "root/two",
        "root/links",
        ".ssh-not/x.pem-dir",
        "outer/.ssh/inner",
    ] {
        base.folder(folder);
    }
    for file in [
        "root/.env",
        "root/id_rsa",
        "root/tls.key",
        "root/x.pem",
        "root/harmless.txt",
        "root/.ssh/config",
        "root/plain/.env.example",
        "root/plain/app.properties",
        "root/plain/.aws/credentials",
        "root/holds/.env",
        "root/holds/app.properties",
        "root/two/z.pem",
        "root/two/b.key",
        ".ssh-not/x.pem-dir/a.txt",
        "outer/.ssh/inner/a.txt",
    ] {
        base.file(file);
    }
    base.link(&base.at("root/harmless.txt"), "root/links/.env");
    let roots = [base.at("root")];
    let check = |rest: &str, roots: &[String]| base.check_with(&base.at(rest), roots, Some(&[]));
    for (rest, name) in [
        ("root/.env", ".env"),
        ("root/id_rsa", "id_rsa"),
        ("root/tls.key", "tls.key"),
        ("root/x.pem", "x.pem"),
        ("root/.ssh/config", ".ssh"),
        ("root/.ssh", ".ssh"),
        ("root/links/.env", ".env"),
        ("root/holds", ".env"),
        ("root/two", "b.key"),
        ("root", ".env"),
    ] {
        assert_eq!(check(rest, &roots), secret(name), "{rest}");
    }
    for rest in ["root/plain", "root/plain/.env.example", "root/harmless.txt"] {
        assert_eq!(check(rest, &roots), None, "{rest}");
    }
    assert_eq!(check("root/plain", &[base.at("root/plain")]), None);
    assert_eq!(
        check(".ssh-not/x.pem-dir/a.txt", &[base.at(".ssh-not/x.pem-dir")]),
        None
    );
    // The deepest usable root decides which parts lie below it.
    let (outer, inner) = (base.at("outer"), base.at("outer/.ssh/inner"));
    for roots in [[inner.clone(), outer.clone()], [outer.clone(), inner.clone()]] {
        assert_eq!(check("outer/.ssh/inner/a.txt", &roots), None);
    }
    assert_eq!(check("outer/.ssh/inner/a.txt", &[outer]), secret(".ssh"));
    // An unusable root comes before the names, the names before the kind, and links before the files in a folder.
    fifo(&base.at("outer/id_rsa"));
    assert_eq!(check("outer/id_rsa", &[base.at("outer")]), secret("id_rsa"));
    base.folder("both");
    base.file("both/a.pem");
    base.file("both/b.txt");
    base.link(&base.at("both/b.txt"), "both/c-link");
    assert_eq!(base.check(&base.at("both"), &[base.at("both")]), short(LINKED));
}

#[test]
fn the_parts_as_given_and_the_real_parts_are_both_tested() {
    let base = Base::new("given");
    for folder in ["root/awsdata", "root/.ssh", ".kube/sub"] {
        base.folder(folder);
    }
    for file in [
        "root/awsdata/creds.txt",
        "root/real.env",
        "root/.ssh/notes.txt",
        ".kube/conf.txt",
        ".kube/sub/x.txt",
    ] {
        base.file(file);
    }
    base.link(&base.at("root/awsdata"), "root/.aws");
    base.link(&base.at("root/awsdata"), "root/plain");
    base.link(&base.at("root/real.env"), "root/notes");
    base.link(&base.at("root/.ssh"), "root/docs");
    let roots = [base.at("root")];
    let aws = base.at("root/.aws");
    for given in [
        format!("{aws}/creds.txt"),
        format!("{aws}/."),
        format!("{aws}//creds.txt"),
        aws.clone(),
    ] {
        assert_eq!(base.check_with(&given, &roots, Some(&[])), secret(".aws"), "{given}");
    }
    let plain = base.at("root/plain");
    for given in [
        format!("{plain}/creds.txt"),
        format!("{plain}/./creds.txt"),
        base.at("root/awsdata/creds.txt"),
    ] {
        assert_eq!(base.check(&given, &roots), None, "{given}");
    }
    for (rest, name) in [
        ("root/notes", "real.env"),
        ("root/docs/notes.txt", ".ssh"),
        ("root/docs", ".ssh"),
    ] {
        assert_eq!(
            base.check_with(&base.at(rest), &roots, Some(&[])),
            secret(name),
            "{rest}"
        );
    }
    // A part above the root, or the root itself, is never tested; the deepest root counts whatever the order.
    let (root, inner) = (base.at(""), base.at(".kube"));
    let conf = base.at(".kube/conf.txt");
    assert_eq!(base.check(&conf, std::slice::from_ref(&inner)), None);
    assert_eq!(base.check(&inner, std::slice::from_ref(&inner)), None);
    for roots in [
        vec![inner.clone(), root.clone()],
        vec![root.clone(), inner.clone()],
        vec![root.clone(), inner.clone(), root.clone()],
        vec![format!("{inner}/"), root.clone()],
    ] {
        assert_eq!(base.check(&conf, &roots), None, "{roots:?}");
        assert_eq!(base.check(&base.at(".kube/sub/x.txt"), &roots), None, "{roots:?}");
    }
    assert_eq!(
        base.check_with(&conf, std::slice::from_ref(&root), Some(&[])),
        secret(".kube")
    );
    let kept = [base.at(".kube/sub/x.txt")];
    assert_eq!(
        base.check_with(&kept[0], &[inner, root], Some(&kept)),
        unusable(FOLDER_HOLDS_PROTECTED)
    );
}

#[test]
fn links_that_loop_and_a_name_under_a_file_are_not_found() {
    let base = Base::new("loop");
    base.folder("root");
    base.file("root/a");
    base.link("loop-b", "root/loop-a");
    base.link("loop-a", "root/loop-b");
    let roots = [base.at("root")];
    for rest in ["root/loop-a", "root/a/x", "root/a/", "root/a/."] {
        assert_eq!(
            base.check(&base.at(rest), &roots),
            short("--from-file: not found"),
            "{rest}"
        );
    }
    // A link whose text goes into /dev is refused whether or not it leads anywhere.
    base.link("/dev/nowhere-ksp", "root/dev-link");
    assert_eq!(
        base.check(&base.at("root/dev-link"), &roots),
        short("--from-file: /proc, /dev or /sys")
    );
}

const PSEUDO: &str = "--from-file: /proc, /dev or /sys";
const NOT_FOUND: &str = "--from-file: not found";

#[test]
fn the_files_of_a_folder_are_tested_in_name_order_not_in_the_order_they_are_listed_in() {
    let base = Base::new("order");
    base.folder("many");
    let names: Vec<String> = (0..30).map(|i| format!("k{i:02}.key")).collect();
    // Made neither in name order nor in its reverse.
    for i in (15..30).chain((0..15).rev()) {
        base.file(&format!("many/{}", names[i]));
    }
    base.file("many/a.txt");
    let dir = base.at("many");
    assert_eq!(
        base.check_with(&dir, std::slice::from_ref(&dir), Some(&[])),
        secret("k00.key")
    );
}

#[test]
fn a_link_to_the_top_or_above_the_temporary_folder_cannot_lead_into_proc_dev_or_sys() {
    let base = Base::new("pseudo");
    base.folder("walk");
    base.file("walk/f.txt");
    base.folder("links");
    let (root, links) = (base.at("walk"), base.at("links"));
    let roots = std::slice::from_ref(&root);
    base.link("/", "links/slash");
    let slash = format!("{links}/slash");
    for tail in [
        "proc/self/status",
        "proc",
        "dev/null",
        "dev",
        "sys",
        "sys/kernel",
        "proc/no-such-file-ks",
    ] {
        assert_eq!(base.check(&format!("{slash}/{tail}"), roots), short(PSEUDO), "{tail}");
    }
    // A live process whose working folder is the root: kubectl would open a path of /proc that ends in the root. A Mac
    // has no /proc, and there the path is refused by its names all the same.
    let mut sleep = crate::exec::command("sleep", &Env::from([("PATH".into(), "/bin:/usr/bin".into())]));
    sleep.arg("60").current_dir(&root);
    let mut child = crate::started::spawn_alone(|| sleep.spawn()).expect("sleep");
    let through = format!("{slash}/proc/{}/cwd/f.txt", child.id());
    let got = base.check(&through, roots);
    child.kill().ok();
    child.wait().ok();
    assert_eq!(got, short(PSEUDO));
    // A link to a folder above the temporary folder, then names that come back down to a second link into /proc.
    let above = std::path::Path::new(&base.0).parent().unwrap();
    base.link(above.to_str().unwrap(), "links/up");
    base.link("/proc/self", "links/self");
    let own = std::path::Path::new(&base.0).file_name().unwrap().to_str().unwrap();
    let back = format!("{links}/up/{own}/data/links/self/cwd/x");
    assert_eq!(base.check(&back, roots), short(PSEUDO));
    // A relative target that climbs into /proc, and a target text under /proc.
    let depth = links.split('/').filter(|part| !part.is_empty()).count();
    base.link(&format!("{}proc/self", "../".repeat(depth + 2)), "links/climb");
    assert_eq!(base.check(&format!("{links}/climb/cwd/x"), roots), short(PSEUDO));
    base.link("/proc/self/fd/0", "walk/fd0");
    assert_eq!(base.check(&format!("{root}/fd0"), roots), short(PSEUDO));
    // The target text alone counts, also where the walk would fail before it reached /proc.
    base.link("/no-such-folder-ks/../proc/self", "walk/text");
    assert_eq!(base.check(&format!("{root}/text"), roots), short(PSEUDO));
    assert_eq!(
        base.check(&format!("/proc/self/root{root}/f.txt"), roots),
        short(PSEUDO)
    );
    // Names that only start like those folders are not under them.
    for name in ["devices", "procfile-ks", "sysx"] {
        for given in [format!("/{name}"), format!("{slash}/{name}")] {
            assert_eq!(base.check(&given, roots), short(NOT_FOUND), "{given}");
        }
    }
    assert_eq!(base.check(&format!("{root}/f.txt"), roots), None);
}

#[test]
fn a_path_that_cannot_be_walked_does_not_exist_and_one_that_can_is_walked_as_the_kernel_walks_it() {
    let base = Base::new("broken");
    base.folder("broken");
    base.link("lb", "broken/la");
    base.link("la", "broken/lb");
    base.link("self", "broken/self");
    base.link("no-such-target", "broken/dangling");
    base.file("broken/end.txt");
    base.link("end.txt", "broken/h0");
    for i in 1..=41 {
        base.link(&format!("h{}", i - 1), &format!("broken/h{i}"));
    }
    // A name under a file cannot be walked, also where ".." would lead out of it again to a link to /.
    base.link("/", "broken/slash");
    base.link("end.txt/../slash/proc/self", "broken/under-file");
    let dir = base.at("broken");
    let roots = std::slice::from_ref(&dir);
    for name in [
        "la",
        "la/x",
        "self",
        "dangling",
        "dangling/x",
        "h41",
        "end.txt/x",
        "under-file",
    ] {
        let given = format!("{dir}/{name}");
        assert_eq!(base.check(&given, roots), short(NOT_FOUND), "{name}");
    }
    // A chain of 31 links, and a link whose target climbs out and back in.
    assert_eq!(base.check(&format!("{dir}/h30"), roots), None);
    base.link("../broken/end.txt", "broken/up-and-back");
    assert_eq!(base.check(&format!("{dir}/up-and-back"), roots), None);
}

#[test]
fn the_real_parts_are_tested_before_the_parts_as_given() {
    let base = Base::new("both");
    base.folder("root/real.env");
    base.file("root/real.env/f.txt");
    base.link(&base.at("root/real.env"), "root/.aws");
    let root = base.at("root");
    let got = base.check_with(&format!("{root}/.aws/f.txt"), std::slice::from_ref(&root), Some(&[]));
    assert_eq!(got, secret("real.env"));
}

// The processor time that this thread has used.
fn thread_time() -> std::time::Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the one struct.
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) },
        0
    );
    let seconds = u64::try_from(time.tv_sec).expect("seconds");
    std::time::Duration::new(seconds, u32::try_from(time.tv_nsec).expect("nanoseconds"))
}

#[test]
fn a_path_of_very_many_parts_is_checked_quickly_and_the_last_part_is_still_tested() {
    // A Mac opens no path of more than 1,023 bytes, Linux of 4,095.
    let long = if cfg!(target_os = "macos") { 450 } else { 1000 };
    let base = Base::new("long");
    let parts = |count: usize| vec!["a"; count].join("/");
    let deep = format!("root/{}", parts(long));
    base.folder(&deep);
    base.file(&format!("{deep}/f.txt"));
    base.file(&format!("{deep}/.env"));
    // A link half way down, so that a link is also walked.
    let half = format!("root/{}", parts(long / 2));
    base.link(&base.at(&format!("{half}/a")), &format!("{half}/b"));
    let via = base.at(&format!("{half}/b/{}/f.txt", parts(long / 2 - 1)));
    let root = base.at("root");
    let roots = std::slice::from_ref(&root);
    // The work of this thread, not the time on the clock: a machine that is busy with other things takes longer.
    let started = thread_time();
    assert_eq!(base.check(&base.at(&format!("{deep}/f.txt")), roots), None);
    let took = thread_time() - started;
    assert!(took.as_secs() < 2, "{took:?}");
    assert_eq!(base.check(&via, roots), None);
    let got = base.check_with(&base.at(&format!("{deep}/.env")), roots, Some(&[]));
    assert_eq!(got, secret(".env"));
}

#[test]
fn a_walk_of_more_than_4096_steps_is_refused_as_a_path_that_does_not_exist() {
    let base = Base::new("steps");
    base.folder("steps");
    let dir = base.at("steps");
    // Each part that is stepped to is one step: each folder of `dir`, the link `s` and each "a" and ".." of its
    // target, each "a" of the tail, and the file.
    let (pairs, uses) = (100, 20);
    let above = dir.split('/').filter(|part| !part.is_empty()).count();
    let tail = 4096 - above - uses * (1 + 2 * pairs) - 1;
    let parts = |count: usize| vec!["a"; count].join("/");
    base.folder(&format!("steps/{}", parts(tail + 1)));
    base.file(&format!("steps/{}/f.txt", parts(tail)));
    base.file(&format!("steps/{}/f.txt", parts(tail + 1)));
    base.file("steps/f.txt");
    base.link(&vec!["a/.."; pairs].join("/"), "steps/s");
    let via = |tail: usize| format!("{dir}/{}/{}/f.txt", vec!["s"; uses].join("/"), parts(tail));
    let roots = std::slice::from_ref(&dir);
    assert_eq!(base.check(&via(tail), roots), None);
    assert!(fs::metadata(via(tail + 1)).unwrap().is_file());
    assert_eq!(base.check(&via(tail + 1), roots), short(NOT_FOUND));
}
