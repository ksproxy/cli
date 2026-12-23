//! test/inventory-access.test.js, with its stand-in file system (common/standin.rs) and with real files.

#[path = "common/standin.rs"]
mod standin;

use ksp_base::Env;
use ksp_base::stand_ins::kinds;
use ksp_inventory::inventory::validate_inventory;
use ksp_inventory::inventory_access::{
    CAN_CHANGE, Checker, FileSystem, FsError, Inspected, Problem, Real, Stat, check_access, check_named, files_of,
    inspect_files, is_private_group, named_files, refusal_lines, refusal_text, unwritable_text,
};
use serde_json::{Value, json};
use standin::StandIn;
use std::os::unix::fs::PermissionsExt;

const INVENTORY: &str = "/home/alice/.config/ksproxy/inventory.json";
const ROOT_INVENTORY: &str = "/etc/ksproxy/inventory.json";
const NSS: &str =
    "passwd:         files systemd\ngroup:          files [SUCCESS=merge] systemd # local\nhosts: files dns\n";
const PASSWD: &str =
    "root:x:0:0::/root:/bin/sh\nalice:x:1000:1000::/home/alice:/bin/sh\nbob:x:1001:1001::/home/bob:/bin/sh\n";
const GROUP: &str = "root:x:0:\nalice:x:1000:\nbob:x:1001:\nstaff:x:50:alice\n";

fn dir(uid: u32, mode: u32) -> Value {
    json!({"uid": uid, "mode": mode, "dir": true})
}

fn file(uid: u32, mode: u32) -> Value {
    json!({"uid": uid, "mode": mode})
}

fn link(uid: u32, to: &str) -> Value {
    json!({"uid": uid, "mode": 0o777, "to": to})
}

fn with(mut tree: Value, more: Value) -> Value {
    for (key, value) in more.as_object().cloned().unwrap() {
        tree[key] = value;
    }
    tree
}

fn gid(mut node: Value, gid: u32) -> Value {
    node["gid"] = gid.into();
    node
}

fn home() -> Value {
    json!({
        "/": dir(0, 0o755),
        "/home": dir(0, 0o755),
        "/home/alice": dir(1000, 0o755),
        "/home/alice/.config": dir(1000, 0o755),
        "/home/alice/.config/ksproxy": dir(1000, 0o700),
        INVENTORY: file(1000, 0o600),
        "/etc": dir(0, 0o755),
        "/etc/ksproxy": dir(0, 0o755),
        ROOT_INVENTORY: file(0, 0o640),
        "/tmp": dir(0, 0o1777),
    })
}

fn debian() -> Value {
    json!({"/etc/nsswitch.conf": NSS, "/etc/passwd": PASSWD, "/etc/group": GROUP})
}

fn stand_in(tree: Value) -> StandIn {
    StandIn {
        tree,
        failures: json!({}),
        files: debian(),
    }
}

fn inspect(fs: &StandIn, files: &[&str], uid: u32, group: u32, missing: bool) -> Inspected {
    let checker = Checker {
        fs,
        uid: Some(uid),
        gid: Some(group),
    };
    let files: Vec<String> = files.iter().map(|&file| file.to_owned()).collect();
    inspect_files(&files, &checker, missing)
}

fn check(tree: Value, files: &[&str]) -> Inspected {
    inspect(&stand_in(tree), files, 1000, 1000, false)
}

fn texts(result: &Inspected) -> Vec<String> {
    let problems = result.problems.iter();
    problems
        .map(|p| format!("{}: {}", p.path, p.reasons.join("; ")))
        .collect()
}

fn fixes(result: &Inspected) -> Vec<(&str, Vec<&str>)> {
    let problems = result.problems.iter();
    problems
        .map(|p| (p.path.as_str(), p.fixes.iter().map(String::as_str).collect()))
        .collect()
}

const NONE: Inspected = Inspected {
    problems: Vec::new(),
    warn: false,
};
const WARN: Inspected = Inspected {
    problems: Vec::new(),
    warn: true,
};

#[test]
fn your_own_file_warns_and_a_file_of_root_does_not() {
    assert_eq!(check(home(), &[INVENTORY]), WARN);
    assert_eq!(check(home(), &[ROOT_INVENTORY]), NONE);
    assert_eq!(check(home(), &["/etc/ksproxy/none.json"]), NONE);
    assert_eq!(check(home(), &[&format!("{ROOT_INVENTORY}/x")]), NONE);
}

#[test]
fn a_file_that_the_group_or_others_can_write_fails_with_the_fix() {
    for (mode, why, fix) in [
        (0o660, "its group", "g"),
        (0o606, "others", "o"),
        (0o666, "its group and others", "go"),
    ] {
        let result = check(
            with(home(), json!({INVENTORY: gid(file(1000, mode), 50)})),
            &[INVENTORY],
        );
        let expected = Problem {
            path: INVENTORY.into(),
            reasons: vec![format!("writable by {why}")],
            fixes: vec![format!("chmod {fix}-w {INVENTORY}")],
        };
        assert_eq!(result.problems, [expected]);
    }
}

#[test]
fn the_folders_above_are_checked_and_a_folder_of_root_asks_for_sudo() {
    let tree = with(
        home(),
        json!({"/home/alice": gid(dir(1000, 0o775), 50), "/home": dir(0, 0o757)}),
    );
    assert_eq!(
        fixes(&check(tree, &[INVENTORY])),
        [
            ("/home/alice", vec!["chmod g-w /home/alice"]),
            ("/home", vec!["sudo chmod o-w /home"])
        ]
    );
    let result = check(
        with(home(), json!({"/home/alice/.config": dir(1001, 0o777)})),
        &[INVENTORY],
    );
    assert_eq!(
        texts(&result),
        ["/home/alice/.config: owned by user 1001, not by you or root; writable by its group and others"]
    );
    assert_eq!(
        fixes(&result),
        [(
            "/home/alice/.config",
            vec![
                "sudo chown $(id -un) /home/alice/.config",
                "sudo chmod go-w /home/alice/.config"
            ]
        )]
    );
}

#[test]
fn only_a_sticky_folder_of_root_may_be_written_by_others() {
    let under = |tmp: Value| {
        with(
            home(),
            json!({"/tmp/ksp": dir(1000, 0o700), "/tmp/ksp/inventory.json": file(1000, 0o600), "/tmp": tmp}),
        )
    };
    let at = ["/tmp/ksp/inventory.json"];
    assert_eq!(check(under(dir(0, 0o1777)), &at), WARN);
    assert_eq!(check(under(dir(0, 0o1775)), &at), WARN);
    assert_eq!(
        texts(&check(under(dir(0, 0o777)), &at)),
        ["/tmp: writable by its group and others"]
    );
    assert_eq!(
        texts(&check(under(dir(1001, 0o1777)), &at)),
        ["/tmp: owned by user 1001, not by you or root; writable by its group and others"]
    );
    let sticky = with(home(), json!({"/tmp/inventory.json": file(1000, 0o1666)}));
    assert_eq!(
        texts(&check(sticky, &["/tmp/inventory.json"])),
        ["/tmp/inventory.json: writable by others"]
    );
    let of_root = with(home(), json!({"/tmp/inventory.json": file(0, 0o1666)}));
    assert_eq!(
        texts(&check(of_root, &["/tmp/inventory.json"])),
        ["/tmp/inventory.json: writable by its group and others"]
    );
}

#[test]
fn a_link_is_checked_by_its_owner_and_its_target_as_the_real_path() {
    let tree = with(
        home(),
        json!({
            "/home/alice/etc": link(1000, "/etc/ksproxy"),
            "/srv": dir(0, 0o755),
            "/srv/ksproxy": link(0, "/etc/ksproxy"),
            "/tmp/ksp": link(1001, "/etc/ksproxy"),
            "/tmp/mine": link(1000, "/etc/ksproxy"),
        }),
    );
    assert_eq!(check(tree.clone(), &["/home/alice/etc/inventory.json"]), WARN);
    assert_eq!(check(tree.clone(), &["/srv/ksproxy/inventory.json"]), NONE);
    assert_eq!(
        texts(&check(tree.clone(), &["/tmp/ksp/inventory.json"])),
        ["/tmp/ksp: owned by user 1001, not by you or root"]
    );
    assert_eq!(check(tree, &["/tmp/mine/inventory.json"]), WARN);
}

#[test]
fn each_link_of_a_chain_is_checked_and_a_link_that_cannot_be_read_fails() {
    let tree = with(
        home(),
        json!({
            "/opt": dir(0, 0o755),
            "/opt/shared": dir(1001, 0o777),
            "/opt/shared/l2": link(0, "/etc/ksproxy"),
            "/home/alice/l1": link(1000, "/opt/shared/l2"),
        }),
    );
    let at = ["/home/alice/l1/inventory.json"];
    assert_eq!(
        texts(&check(tree.clone(), &at)),
        ["/opt/shared: owned by user 1001, not by you or root; writable by its group and others"]
    );
    for (failure, why) in [
        (json!({"code": "EACCES"}), "EACCES"),
        (json!({"message": "odd"}), "odd"),
    ] {
        let mut fs = stand_in(tree.clone());
        fs.failures = json!({"readlink": {"/home/alice/l1": failure}});
        let result = inspect(&fs, &at, 1000, 1000, false);
        assert!(
            texts(&result).contains(&format!("/home/alice/l1: cannot be checked: {why}")),
            "{result:?}"
        );
    }
}

#[test]
fn the_file_itself_may_be_a_link() {
    let tree = with(
        home(),
        json!({"/home/alice/inv.json": link(1000, ROOT_INVENTORY), "/home/alice/bad.json": link(1001, ROOT_INVENTORY)}),
    );
    assert_eq!(check(tree.clone(), &["/home/alice/inv.json"]), WARN);
    assert_eq!(
        texts(&check(tree, &["/home/alice/bad.json"])),
        ["/home/alice/bad.json: owned by user 1001, not by you or root"]
    );
}

#[test]
fn as_root_there_is_no_chown_fix_and_root_is_warned_of_its_own_file() {
    let result = inspect(&stand_in(home()), &[INVENTORY], 0, 0, false);
    let paths = [
        INVENTORY,
        "/home/alice/.config/ksproxy",
        "/home/alice/.config",
        "/home/alice",
    ];
    assert_eq!(fixes(&result), paths.map(|path| (path, Vec::new())));
    assert_eq!(inspect(&stand_in(home()), &[ROOT_INVENTORY], 0, 0, false), WARN);
}

#[test]
fn a_link_to_a_folder_of_another_user_is_named_as_given_first() {
    let tree = with(
        home(),
        json!({
            "/data": dir(1001, 0o755),
            "/data/cfg": dir(1001, 0o755),
            "/data/cfg/inventory.json": file(1001, 0o600),
            "/home/alice/cfg": link(1000, "/data/cfg"),
        }),
    );
    let by = "owned by user 1001, not by you or root";
    assert_eq!(
        texts(&check(tree, &["/home/alice/cfg/inventory.json"])),
        ["/home/alice/cfg/inventory.json", "/data/cfg", "/data"].map(|path| format!("{path}: {by}"))
    );
}

#[test]
fn a_failing_folder_is_named_once_and_a_path_that_cannot_be_checked_says_its_code() {
    let tree = with(
        home(),
        json!({"/home/alice/.config": dir(1001, 0o755), "/home/alice/.config/ksproxy/two.json": file(1000, 0o600)}),
    );
    let result = check(tree, &[INVENTORY, INVENTORY, "/home/alice/.config/ksproxy/two.json"]);
    assert_eq!(
        texts(&result),
        ["/home/alice/.config: owned by user 1001, not by you or root"]
    );
    for (call, path, failure, said) in [
        ("realpath", INVENTORY, json!({"code": "EACCES"}), "EACCES"),
        ("realpath", INVENTORY, json!({"message": "odd"}), "odd"),
        ("lstat", "/home", json!({"code": "EACCES"}), "EACCES"),
        ("lstat", "/home", json!({"message": "odd"}), "odd"),
    ] {
        let mut fs = stand_in(home());
        fs.failures = json!({call: {path: failure}});
        let result = inspect(&fs, &[INVENTORY], 1000, 1000, false);
        assert_eq!(texts(&result), [format!("{path}: cannot be checked: {said}")]);
        assert!(result.problems[0].fixes.is_empty());
    }
}

#[test]
fn without_a_user_id_nothing_is_checked() {
    let fs = stand_in(json!({}));
    let checker = Checker {
        fs: &fs,
        uid: None,
        gid: None,
    };
    assert_eq!(inspect_files(&[INVENTORY.to_owned()], &checker, false), NONE);
    // The check of this process has its ids.
    let own = Checker::own();
    // SAFETY: neither takes anything nor can fail.
    #[allow(unsafe_code)]
    let ids = unsafe { (libc::getuid(), libc::getgid()) };
    assert_eq!((own.uid, own.gid), (Some(ids.0), Some(ids.1)));
}

#[test]
fn the_refusal_says_why_then_one_line_for_each() {
    let problem = |path: &str, reason: &str, fix: &[&str]| Problem {
        path: path.into(),
        reasons: vec![reason.into()],
        fixes: fix.iter().map(|&fix| fix.into()).collect(),
    };
    let problems = [
        problem("/a b/x", "writable by others", &["chmod go-w '/a b/x'"]),
        problem("/c\u{1b}[31m", "cannot be checked: EACCES", &[]),
    ];
    assert_eq!(
        refusal_lines(&problems, "the inventory"),
        [
            "the inventory can be changed by other users, so it is not used:",
            "  /a b/x: writable by others; fix: chmod go-w '/a b/x'",
            "  /c\\u001b[31m: cannot be checked: EACCES",
        ]
    );
    assert_eq!(
        refusal_text(&problems, "the inventory"),
        "the inventory can be changed by other users, so it is not used: /a b/x: writable by others; fix: chmod go-w '/a b/x' | /c\\u001b[31m: cannot be checked: EACCES"
    );
    assert!(!CAN_CHANGE.contains('\n') && CAN_CHANGE.starts_with("you can change the inventory"));
}

#[test]
fn a_path_with_a_quote_is_quoted_for_the_fix() {
    let tree = with(home(), json!({"/home/alice/it's": file(1000, 0o666)}));
    let result = check(tree, &["/home/alice/it's"]);
    assert_eq!(result.problems[0].fixes, ["chmod o-w '/home/alice/it'\\''s'"]);
}

#[test]
fn real_files_one_that_only_you_can_write_and_one_that_others_can() {
    let dir = std::env::temp_dir().join(format!("ksp-access-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let folder = dir.to_str().unwrap();
    let env: Env = [("KSPROXY_CONFIG_DIR".to_owned(), folder.to_owned())]
        .into_iter()
        .collect();
    let file = format!("{folder}/inventory.json");
    assert_eq!(
        files_of(&[None, Some("web")], &env).unwrap(),
        [file.clone(), format!("{folder}/projects/web.json")]
    );
    let checked = |file_mode: Option<u32>| {
        if let Some(mode) = file_mode {
            std::fs::write(&file, "{}").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        check_access(&[None], &env, &Checker::own()).unwrap()
    };
    let empty = checked(None);
    assert!(empty.refusal.is_none() && !empty.warn && empty.problems.is_empty());
    let own = checked(Some(0o600));
    assert!(own.refusal.is_none() && own.warn, "{own:?}");
    let open = checked(Some(0o606));
    assert!(!open.warn);
    assert_eq!(
        open.refusal.unwrap(),
        [
            "the inventory can be changed by other users, so it is not used:".to_owned(),
            format!("  {file}: writable by others; fix: chmod o-w {file}"),
        ]
    );
    // A relative path is one of the folder that this runs in.
    let relative = inspect_files(&["no-such-file".to_owned()], &Checker::own(), false);
    assert!(relative.problems.is_empty());
    // The calls of the real file system, with their codes.
    let link = format!("{folder}/link");
    std::os::unix::fs::symlink("inventory.json", &link).unwrap();
    assert_eq!(Real.realpath(&link).unwrap(), file);
    assert_eq!(Real.readlink(&link).unwrap(), "inventory.json");
    assert!(Real.lstat(&link).unwrap().is_link && !Real.stat(&link).unwrap().is_link);
    assert_eq!(Real.read(&file).unwrap(), b"{}");
    let none = format!("{folder}/none");
    for failed in [
        Real.realpath(&none).err(),
        Real.lstat(&none).err(),
        Real.stat(&none).err(),
        Real.readlink(&none).err(),
        Real.read(&none).err(),
    ] {
        assert_eq!(failed.and_then(|error| error.code).as_deref(), Some("ENOENT"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_write_that_is_not_allowed_says_who_may() {
    let owners = |tree: Value| stand_in(with(json!({"/": dir(0, 0o755)}), tree));
    let denied = Some("EACCES");
    let text = unwritable_text(ROOT_INVENTORY, denied, &owners(json!({"/etc": dir(0, 0o755)}))).unwrap();
    assert_eq!(
        text,
        "cannot write /etc/ksproxy/inventory.json: /etc is owned by root and you cannot write there, so it needs sudo to change (not sudo ksproxy: its home folder would be the one of root); see Inventory permissions in the README"
    );
    let srv = owners(json!({"/srv": dir(1001, 0o755)}));
    assert_eq!(
        unwritable_text("/srv/a/inventory.json", Some("EROFS"), &srv).unwrap(),
        "cannot write /srv/a/inventory.json: no permission to write in /srv (EROFS)"
    );
    let nothing = stand_in(json!({}));
    assert_eq!(
        unwritable_text("/srv/a/inventory.json", Some("EPERM"), &nothing).unwrap(),
        "cannot write /srv/a/inventory.json: no permission to write in / (EPERM)"
    );
    assert_eq!(
        unwritable_text("/srv/a/inventory.json", Some("ENOTDIR"), &nothing),
        None
    );
    assert_eq!(unwritable_text("/srv/a/inventory.json", None, &nothing), None);
}

#[test]
fn a_group_writable_node_passes_only_when_its_group_is_your_private_group() {
    let mine = with(
        home(),
        json!({INVENTORY: file(1000, 0o660), "/home/alice/.config": dir(1000, 0o775)}),
    );
    assert_eq!(check(mine.clone(), &[INVENTORY]), WARN);
    let of_group = |path: &str| format!("{path}: writable by its group");
    let refused = [of_group(INVENTORY), of_group("/home/alice/.config")];
    for other in [file(0, 0o660), gid(file(1000, 0o660), 50)] {
        let tree = with(mine.clone(), json!({INVENTORY: other}));
        assert!(texts(&check(tree, &[INVENTORY])).contains(&of_group(INVENTORY)));
    }
    let others = |files: Value| {
        let mut fs = stand_in(mine.clone());
        fs.files = files;
        texts(&inspect(&fs, &[INVENTORY], 1000, 1000, false))
    };
    let group = |text: &str| others(with(debian(), json!({"/etc/group": text})));
    assert_eq!(group("alice:x:1000:alice,bob\n"), refused);
    assert!(group("alice:x:1000:alice\n").is_empty());
    assert_eq!(group("team:x:1000:\n"), refused);
    assert_eq!(group("root:x:0:\n"), refused);
    assert!(group(&format!("# comment\n{GROUP}")).is_empty());
    let passwd = |text: &str| others(with(debian(), json!({"/etc/passwd": text})));
    assert_eq!(
        passwd(&format!("{PASSWD}carol:x:1002:1000::/home/carol:/bin/sh\n")),
        refused
    );
    assert_eq!(passwd("bob:x:1001:1001::/home/bob:/bin/sh\n"), refused);
    assert_eq!(others(json!({"/etc/group": GROUP})), refused);
    assert_eq!(others(json!({"/etc/passwd": PASSWD})), refused);
}

#[test]
fn a_private_group_needs_one_line_of_its_gid_local_sources_and_plain_numbers() {
    let private = |uid: u32, group: Option<u32>, more: Value| {
        let mut fs = stand_in(json!({}));
        fs.files = with(debian(), more);
        is_private_group(uid, group, &fs)
    };
    assert!(private(1000, Some(1000), json!({})));
    assert!(!private(1000, None, json!({})));
    assert!(!private(
        1000,
        Some(1000),
        json!({"/etc/group": "alice:x:1000:\nevil:x:1000:bob\n"})
    ));
    assert!(!private(
        1000,
        Some(1000),
        json!({"/etc/group": "alice:x:1000:\n+::::\n"})
    ));
    assert!(!private(
        1000,
        Some(1000),
        json!({"/etc/passwd": format!("-x\n{PASSWD}")})
    ));
    assert!(!private(
        0,
        Some(0),
        json!({"/etc/passwd": "alice:x::0::/h:/bin/sh\n", "/etc/group": "alice:x::\n"})
    ));
    assert!(!private(
        1000,
        Some(1000),
        json!({"/etc/passwd": "alice:x:0x3e8:1000::/h:/bin/sh\n"})
    ));
    for nss in [
        "passwd: files sssd\ngroup: files\n",
        "passwd: files\ngroup: files ldap\n",
        "passwd: compat\n",
    ] {
        assert!(!private(1000, Some(1000), json!({"/etc/nsswitch.conf": nss})), "{nss}");
    }
    let mut none = stand_in(json!({}));
    none.files = json!({"/etc/passwd": PASSWD, "/etc/group": GROUP});
    assert!(!is_private_group(1000, Some(1000), &none));
    // macOS: the group staff lists root.
    let mac = json!({
        "/etc/passwd": "root:*:0:0::/var/root:/bin/sh\nalice:*:501:20::/Users/alice:/bin/sh\n",
        "/etc/group": "wheel:*:0:root\nstaff:*:20:root\n",
    });
    assert!(!private(501, Some(20), mac));
}

#[test]
fn the_files_that_inventories_name_are_checked_and_never_key_files() {
    let of = |raw: Value| validate_inventory(&raw, &kinds()).unwrap();
    // The stand-in kinds give an entry as it is, so `options` stands as written.
    let first = of(json!({
        "extraCaFiles": ["/etc/ca.pem"],
        "ssh": [{"name": "a", "options": ["UserKnownHostsFile=/etc/known_hosts"], "identityFile": "/home/alice/key"},
                {"name": "b", "options": []}],
        "kubernetes": [{"name": "c", "tunnel": {"options": ["UserKnownHostsFile=/etc/kube_hosts"]}}, {"name": "d"}],
        "postgres": [{"name": "db1", "tunnel": {"host": "bastion1.example.com",
                      "options": ["UserKnownHostsFile=/etc/route_hosts"]}}],
    }));
    let second = of(
        json!({"extraCaFiles": ["/etc/ca.pem"], "ssh": [{"name": "a", "options": ["UserKnownHostsFile=/dev/null"]}]}),
    );
    let both = [&first, &second];
    assert_eq!(
        named_files(&both),
        ["/etc/ca.pem", "/etc/known_hosts", "/etc/kube_hosts"]
    );
    let tree = with(
        home(),
        json!({"/etc/ca.pem": file(0, 0o644), "/etc/known_hosts": file(1001, 0o644), "/etc/kube_hosts": file(0, 0o666)}),
    );
    let fs = stand_in(tree);
    let checker = Checker {
        fs: &fs,
        uid: Some(1000),
        gid: Some(1000),
    };
    let refused = check_named(&both, &checker);
    assert_eq!(
        refused.refusal.unwrap(),
        [
            "a file that the inventory names can be changed by other users, so it is not used:",
            "  /etc/known_hosts: owned by user 1001, not by you or root; fix: sudo chown $(id -un) /etc/known_hosts",
            "  /etc/kube_hosts: writable by its group and others; fix: sudo chmod go-w /etc/kube_hosts",
        ]
    );
    let none = check_named(&[&of(json!({}))], &checker);
    assert!(none.refusal.is_none() && none.problems.is_empty() && !none.warn);
}

#[test]
fn a_named_file_that_is_not_there_holds_its_nearest_folder_to_the_rule() {
    let tree = with(home(), json!({"/tmp/kh-dir": dir(1000, 0o700)}));
    let run = |path: &str| inspect(&stand_in(tree.clone()), &[path], 1000, 1000, true);
    let note =
        "the inventory names a file in it that is not there yet: name a file in a folder that only you can write";
    assert_eq!(
        texts(&run("/tmp/kh")),
        [format!("/tmp: writable by its group and others; {note}")]
    );
    assert!(run("/tmp/kh").problems[0].fixes.is_empty());
    assert_eq!(run("/tmp/kh-dir/a/b/kh"), WARN);
    // The same folder met above a file that is there, where the sticky bit is fine, does not hide it.
    let there = with(tree.clone(), json!({"/tmp/kh-dir/ca.pem": file(1000, 0o600)}));
    let both = inspect(&stand_in(there), &["/tmp/kh-dir/ca.pem", "/tmp/kh"], 1000, 1000, true);
    assert_eq!(
        both.problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        ["/tmp"]
    );
    for (failure, said) in [
        (json!({"code": "EACCES"}), "EACCES"),
        (json!({"message": "odd"}), "odd"),
    ] {
        let mut fs = stand_in(tree.clone());
        fs.failures = json!({"realpath": {"/tmp/kh-dir": failure}});
        let result = inspect(&fs, &["/tmp/kh-dir/kh"], 1000, 1000, true);
        assert_eq!(texts(&result), [format!("/tmp/kh-dir: cannot be checked: {said}")]);
    }
    // The root, when nothing above the file is there.
    assert_eq!(
        inspect(
            &stand_in(json!({"/": dir(0, 0o755)})),
            &["/nowhere/at/all"],
            1000,
            1000,
            true
        ),
        NONE
    );
    let nothing = inspect(&stand_in(json!({})), &["/nowhere/at/all"], 1000, 1000, true);
    assert_eq!(texts(&nothing), ["/: cannot be checked: ENOENT"]);
}

// The layout of macOS: /tmp and /var are links, with a relative target, to folders of /private that root owns.
fn mac() -> Value {
    json!({
        "/": dir(0, 0o755),
        "/private": dir(0, 0o755),
        "/private/tmp": dir(0, 0o1777),
        "/private/tmp/x": dir(1000, 0o700),
        "/private/tmp/x/inventory.json": file(1000, 0o600),
        "/private/var": dir(0, 0o755),
        "/private/var/folders": dir(0, 0o755),
        "/private/var/folders/zz": dir(1000, 0o700),
        "/private/var/folders/zz/inventory.json": file(1000, 0o600),
        "/tmp": {"uid": 0, "mode": 0o755, "to": "private/tmp"},
        "/var": {"uid": 0, "mode": 0o755, "to": "private/var"},
    })
}

#[test]
fn the_links_of_macos_pass_and_a_link_that_is_the_file_is_checked_strictly() {
    for path in [
        "/tmp/x/inventory.json",
        "/var/folders/zz/inventory.json",
        "/private/tmp/x/inventory.json",
    ] {
        assert_eq!(check(mac(), &[path]), WARN, "{path}");
    }
    let tree = with(
        mac(),
        json!({"/home": dir(0, 0o755), "/home/alice": dir(1000, 0o755), "/home/alice/inv.json": link(1000, "/tmp")}),
    );
    let result = check(tree, &["/home/alice/inv.json"]);
    assert_eq!(texts(&result), ["/private/tmp: writable by its group and others"]);
    assert!(result.problems[0].fixes.is_empty());
    let tree = with(
        mac(),
        json!({"/srv": dir(0, 0o777), "/srv/cfg": dir(1000, 0o700), "/srv/cfg/inventory.json": file(1000, 0o600),
            "/private/tmp/cfg": link(1000, "/srv/cfg")}),
    );
    assert_eq!(
        texts(&check(tree, &["/tmp/cfg/inventory.json"])),
        ["/srv: writable by its group and others"]
    );
    let new = inspect(&stand_in(mac()), &["/tmp/new.json"], 1000, 1000, true);
    assert_eq!(new.problems[0].path, "/private/tmp");
    assert!(new.problems[0].fixes.is_empty());
    assert_eq!(inspect(&stand_in(mac()), &["/tmp/x/new.json"], 1000, 1000, true), WARN);
}

// The real path as `fs.realpathSync` of Node gives it.
#[test]
fn the_real_path_is_the_one_that_node_gives() {
    let dir = std::env::temp_dir().join(format!("ksp-real-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("other/sub")).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let base = dir.to_str().unwrap();
    let link = |to: &str, name: &str| std::os::unix::fs::symlink(to, dir.join(name)).unwrap();
    std::fs::write(dir.join("x"), "1").unwrap();
    std::fs::write(dir.join("other/x"), "2").unwrap();
    link("other/sub", "dirlink");
    link("dirlink/../x", "l");
    link("loop", "loop");
    link("nowhere", "broken");
    let real = |name: &str| {
        Real.realpath(&format!("{base}/{name}"))
            .map_err(|error| error.code.unwrap_or_default())
    };
    assert_eq!(real("l"), Ok(format!("{base}/x")));
    assert_eq!(real("dirlink"), Ok(format!("{base}/other/sub")));
    assert_eq!(real("dirlink/../x"), Ok(format!("{base}/x")));
    assert_eq!(real("loop"), Err("ELOOP".into()));
    assert_eq!(real("broken"), Err("ENOENT".into()));
    assert_eq!(real("x/y"), Err("ENOTDIR".into()));
    assert_eq!(real("none"), Err("ENOENT".into()));
    assert_eq!(Real.realpath("/"), Ok("/".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_known_hosts_files_of_the_routes_of_port_forwards_are_named_files() {
    let raw = json!({"portforwards": {"ssh": [{"name": "via", "to": "192.0.2.30:6379", "host": "bastion1.example.com",
                     "options": ["UserKnownHostsFile=/etc/route_hosts"]}]}});
    let inventory = validate_inventory(&raw, &kinds()).unwrap();
    assert_eq!(named_files(&[&inventory]), ["/etc/route_hosts"]);
}

#[test]
fn a_named_file_that_is_not_there_is_refused_for_a_folder_that_others_can_write() {
    let raw = json!({"ssh": [{"name": "a", "options": ["UserKnownHostsFile=/tmp/kh"]}]});
    let inventory = validate_inventory(&raw, &kinds()).unwrap();
    let fs = stand_in(home());
    let checker = Checker {
        fs: &fs,
        uid: Some(1000),
        gid: Some(1000),
    };
    let problems = check_named(&[&inventory], &checker).problems;
    let paths: Vec<&str> = problems.iter().map(|problem| problem.path.as_str()).collect();
    assert_eq!(paths, ["/tmp"]);
}

// A gid is digits alone, as /^\d+$/ takes it, and a part in brackets of nsswitch.conf stands for a space.
#[test]
fn a_gid_of_other_signs_is_no_gid_and_brackets_part_two_sources() {
    let private = |more: Value| {
        let mut fs = stand_in(json!({}));
        for (name, text) in more.as_object().unwrap() {
            fs.files[name] = text.clone();
        }
        is_private_group(1000, Some(1000), &fs)
    };
    assert!(private(json!({})));
    for gid in ["1e3", "+1000", "1000.0"] {
        let group = format!("alice:x:{gid}:\n");
        assert!(!private(json!({"/etc/group": group})), "{gid}");
    }
    let nss = "passwd: files[NOTFOUND=return]systemd\ngroup: files\n";
    assert!(private(json!({"/etc/nsswitch.conf": nss})));
}

// The folder that stands in for a missing file cannot be resolved: that is all that is said about it.
#[test]
fn a_folder_that_stands_in_and_cannot_be_resolved_is_not_walked() {
    let mut fs = stand_in(home());
    fs.failures = json!({"realpath": {"/tmp": {"code": "EACCES"}}});
    let result = inspect(&fs, &["/tmp/kh"], 1000, 1000, true);
    assert_eq!(texts(&result), ["/tmp: cannot be checked: EACCES"]);
}

// A file system that changes under the check: a path that was resolved is a link to itself when it is walked.
struct Itself(std::cell::Cell<u32>);

impl FileSystem for Itself {
    fn realpath(&self, path: &str) -> Result<String, FsError> {
        Ok(path.to_owned())
    }
    fn lstat(&self, path: &str) -> Result<Stat, FsError> {
        self.0.set(self.0.get() + 1);
        assert!(self.0.get() < 100, "the walk does not end");
        let link = path == "/l";
        Ok(Stat {
            uid: 0,
            gid: 0,
            mode: 0o755,
            dev: 1,
            ino: if link { 2 } else { 1 },
            is_dir: !link,
            is_link: link,
        })
    }
    fn stat(&self, path: &str) -> Result<Stat, FsError> {
        self.lstat(path)
    }
    fn readlink(&self, _: &str) -> Result<String, FsError> {
        Ok("/l".to_owned())
    }
    fn read(&self, _: &str) -> Result<Vec<u8>, FsError> {
        Ok(Vec::new())
    }
}

#[test]
fn a_node_is_walked_once_so_that_the_walk_ends() {
    let fs = Itself(std::cell::Cell::new(0));
    let checker = Checker {
        fs: &fs,
        uid: Some(1000),
        gid: Some(1000),
    };
    assert_eq!(inspect_files(&["/l".to_owned()], &checker, false), NONE);
}
