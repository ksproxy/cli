use super::address::{Interface, own_interfaces};
use super::book::Book;
use super::claim::Claim;
use super::*;
use crate::testing::{Dir, mode_of, names_in};
use ksp_base::{answers, session, time};
use serde_json::json;
use std::fs;
use std::io;

pub(super) mod server;

const T0: i64 = 1_795_341_600_000; // 2026-11-22T10:00:00Z

fn address(host: &str, port: u16) -> Address {
    Address {
        host: host.into(),
        port,
    }
}

fn interfaces(value: &Value) -> Vec<Interface> {
    let mut all = Vec::new();
    for (name, entries) in value.as_object().unwrap() {
        for entry in entries.as_array().unwrap() {
            all.push(Interface {
                name: name.clone(),
                address: entry["address"].as_str().unwrap().parse().unwrap(),
            });
        }
    }
    all
}

#[test]
fn the_recorded_answers() {
    let parsed = answers::check("listen", "parseListen", |args| {
        let own = args.get(1).map_or_else(own_interfaces, interfaces);
        // What is no text cannot come here.
        let address = parse_listen(args[0].as_str().unwrap_or_default(), &own)?;
        let family = if address.is_v6() { 6 } else { 4 };
        Ok(json!({"host": address.host, "port": address.port, "family": family}))
    });
    let hosts = answers::check("listen", "allowedHosts", |args| {
        let port = |value: &Value| u16::try_from(value.as_u64().unwrap()).unwrap();
        let own = address(args[0]["host"].as_str().unwrap(), 0);
        Ok(allowed_hosts(&own, port(&args[1])).into())
    });
    let names = answers::check("listen", "clientName", |args| {
        Ok(client_name(Some(&args[0]).filter(|info| info.get("$").is_none())).into())
    });
    let paths = answers::check("listen", "listenPath", |args| {
        let env = args[0].as_object().unwrap().iter();
        let env: Env = env.map(|(k, v)| (k.clone(), v.as_str().unwrap().into())).collect();
        Ok(listen_path(&env)?.into())
    });
    assert_eq!((parsed + hosts + names + paths, hosts, names), (182, 6, 115));
}

#[test]
fn this_machine_has_its_loopback_address() {
    let own = own_interfaces();
    let names: Vec<_> = own.iter().filter(|i| i.address.to_string() == "127.0.0.1").collect();
    assert!(names.len() == 1 && names[0].name.starts_with("lo"), "{own:?}");
    assert_eq!(parse_listen("127.0.0.1:7443", &own), Ok(address("127.0.0.1", 7443)));
}

#[test]
fn the_limits() {
    let limits = Limits::default();
    let counts = [
        limits.max_connections,
        limits.max_per_address,
        limits.max_calls,
        limits.max_body,
    ];
    assert_eq!(counts, [64, 16, 16, 262_144]);
    assert_eq!((limits.wrong_max, limits.max_clients), (10, 1000));
    let times = [
        limits.request,
        limits.idle,
        limits.wrong_window,
        limits.block,
        limits.listen_write,
        limits.close_wait,
    ];
    assert_eq!(times.map(|time| time.as_secs()), [10, 60, 60, 60, 2, 5]);
}

#[test]
fn without_a_start_time_the_file_names_the_pid_alone() {
    let me = std::process::id();
    let text = |started| {
        let said = Record {
            started,
            tls: true,
            key_file: None,
            counts: None,
        };
        listen_text(&said, &["127.0.0.1:1".into()], vec![json!({"from": "a"})])
    };
    let rest = "  \"addresses\": [\n    \"127.0.0.1:1\"\n  ],\n  \"tls\": true,\n  \"keyFile\": null,\n  \"clients\": [\n    {\n      \"from\": \"a\"\n    }\n  ]\n}\n";
    let start = format!("{{\n  \"version\": 1,\n  \"pid\": {me},\n");
    assert_eq!(text(None), format!("{start}{rest}"));
    assert_eq!(
        text(Some(5000)),
        format!("{start}  \"processStartedAt\": 5000,\n{rest}")
    );
}

fn refused(from: &str, count: u64) -> Event {
    Event::Refused {
        from: from.into(),
        count,
    }
}

fn book(limits: Limits) -> Book {
    Book::new(&limits)
}

fn froms(book: &Book) -> Vec<String> {
    let list = book.list();
    list.iter().map(|c| c["from"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn the_book_counts_connections_wrong_tokens_names_and_calls() {
    let mut book = book(Limits {
        max_clients: 2,
        ..Limits::default()
    });
    let (a, b) = ("192.0.2.1", "192.0.2.2");
    book.opened(a);
    book.opened(a);
    book.closed(a);
    assert!(book.list().is_empty(), "an open connection alone makes no record");
    assert_eq!((book.open_of(a), book.open_of(b), book.open()), (1, 0, 1));
    let events: Vec<_> = (0..9).filter_map(|i| book.wrong(a, T0 + i * 1000)).collect();
    assert_eq!(events, [refused(a, 1)], "the first at once, the next ones wait");
    assert_eq!(book.blocked_ms(a, T0 + 8000), 0);
    assert_eq!(book.wrong(a, T0 + 9000), None);
    let blocked = [9000, 68_999, 69_000].map(|ms| book.blocked_ms(a, T0 + ms));
    assert_eq!((blocked, book.blocked_ms(b, T0 + 9000)), ([60_000, 1, 0], 0));
    book.wrong(a, T0 + 69_000);
    assert_eq!(
        book.blocked_ms(a, T0 + 69_000),
        0,
        "the count starts again after a block"
    );
    assert_eq!(book.report(), [refused(a, 10)]);
    let first = time::iso_string(T0);
    assert_eq!(
        book.list(),
        [
            json!({"from": a, "client": "unknown", "firstSeen": first, "lastCall": null, "calls": 0, "projects": [], "open": 1, "wrong": 11})
        ]
    );
    // Wrong tokens spread over more than a minute never block.
    for i in 0..12 {
        book.wrong(b, T0 + i * 7000);
    }
    assert_eq!(book.blocked_ms(b, T0 + 77_000), 0);
    // One of just a minute ago counts no more.
    let c = "192.0.2.9";
    let mut other = Book::new(&Limits::default());
    for ms in [0, 1, 1, 1, 1, 1, 1, 1, 1, 60_000] {
        other.wrong(c, T0 + ms);
    }
    assert_eq!(other.blocked_ms(c, T0 + 60_000), 0);
    other.wrong(c, T0 + 60_000);
    assert_eq!(other.blocked_ms(c, T0 + 60_000), 60_000);
    book.named(b, "agent 1", "program 1", T0 + 80_000);
    let connected = Event::Connected {
        from: b.into(),
        client: "agent 1".into(),
        project: "shop".into(),
    };
    assert_eq!(book.called(b, "shop", T0 + 81_000), ("agent 1".into(), Some(connected)));
    assert_eq!(book.called(b, "ops", T0 + 82_000), ("agent 1".into(), None));
    assert_eq!(book.called(b, "shop", T0 + 83_000), ("agent 1".into(), None));
    assert_eq!(
        js::stringify(&book.list()[1]),
        js::stringify(
            &json!({"from": b, "client": "agent 1", "firstSeen": first, "lastCall": time::iso_string(T0 + 83_000), "calls": 3, "projects": ["shop", "ops"], "open": 0, "wrong": 12})
        )
    );
    // A third address drops the record seen first with no open connection and no block: b, since a has a connection.
    assert_eq!(book.called("192.0.2.3", "default", T0 + 90_000).0, "unknown");
    assert_eq!(froms(&book), [a, "192.0.2.3"]);
    book.closed(a);
    assert_eq!((book.open_of(a), book.open()), (0, 0));
}

#[test]
fn refused_events_wait_for_the_report_and_name_ten_addresses() {
    let mut book = book(Limits::default());
    let a = "192.0.2.1";
    let events: Vec<_> = (0..10).filter_map(|i| book.wrong(a, T0 + i * 100)).collect();
    assert_eq!((events, book.report()), (vec![refused(a, 1)], vec![refused(a, 9)]));
    // The next one waits for the next report, which still comes after the one that reported.
    assert_eq!(book.wrong(a, T0 + 70_000), None);
    assert_eq!(book.report(), [refused(a, 1)]);
    assert!(book.report().is_empty());
    assert_eq!(book.wrong(a, T0 + 200_000), Some(refused(a, 1)));
    assert!(book.report().is_empty() && book.report().is_empty());

    // Twelve addresses, the first with two wrong tokens, the last with thirteen.
    let many: Vec<String> = (20..32).map(|i| format!("192.0.2.{i}")).collect();
    let mut events = Vec::new();
    for (i, from) in many.iter().enumerate() {
        events.extend((0..i + 2).filter_map(|k| book.wrong(from, T0 + 300_000 + k as i64)));
    }
    let ten = |count: fn(usize) -> u64| {
        let ten = many.iter().take(10).enumerate();
        ten.map(|(i, from)| refused(from, count(i))).collect::<Vec<_>>()
    };
    assert_eq!(events, ten(|_| 1));
    let mut due = ten(|i| i as u64 + 1);
    due.push(refused("2 other addresses", 12 + 13));
    assert_eq!(book.report(), due);
    for from in &many[1..] {
        assert_eq!(book.wrong(from, T0 + 400_000), None);
    }
    let due = book.report();
    assert_eq!((due.len(), due.last()), (11, Some(&refused("1 other address", 1))));
}

#[test]
fn many_new_addresses_give_few_events() {
    let mut book = book(Limits::default());
    let all: Vec<String> = (0..500).map(|i| format!("fd00::{i:x}")).collect();
    let once = |from: &[String]| from.iter().map(|from| refused(from, 1)).collect::<Vec<_>>();
    let mut wrong = |from: &[String]| from.iter().filter_map(|from| book.wrong(from, T0)).collect::<Vec<_>>();
    assert_eq!(wrong(&all), once(&all[..10]));
    let mut due = once(&all[10..20]);
    due.push(refused("480 other addresses", 480));
    assert_eq!(book.report(), due);
    // The tick starts a new window: ten more can be reported at once.
    assert!(book.report().is_empty());
    let events: Vec<_> = all[..12].iter().filter_map(|from| book.wrong(from, T0)).collect();
    assert_eq!(events, once(&all[..10]));
}

#[test]
fn a_full_book_drops_the_first_that_is_idle() {
    let mut book = book(Limits {
        max_clients: 3,
        ..Limits::default()
    });
    let block = |book: &mut Book, from: &str, at: i64| (0..10).for_each(|_| drop(book.wrong(from, at)));
    block(&mut book, "192.0.2.1", T0);
    book.opened("192.0.2.2");
    for (from, at) in [("192.0.2.2", 0), ("192.0.2.3", 0), ("192.0.2.4", 1000)] {
        book.called(from, "shop", T0 + at);
    }
    assert_eq!(
        froms(&book),
        ["192.0.2.1", "192.0.2.2", "192.0.2.4"],
        "neither blocked nor connected"
    );
    assert_eq!(book.blocked_ms("192.0.2.1", T0 + 1000), 59_000);
    block(&mut book, "192.0.2.4", T0 + 2000);
    book.called("192.0.2.5", "shop", T0 + 3000);
    assert_eq!(
        froms(&book),
        ["192.0.2.2", "192.0.2.4", "192.0.2.5"],
        "the first not connected"
    );
    book.opened("192.0.2.4");
    book.opened("192.0.2.5");
    book.called("192.0.2.6", "shop", T0 + 4000);
    assert_eq!(
        froms(&book),
        ["192.0.2.4", "192.0.2.5", "192.0.2.6"],
        "every record connected: the first"
    );
    // A block that has ended is no block.
    book.closed("192.0.2.4");
    book.closed("192.0.2.5");
    book.called("192.0.2.7", "shop", T0 + 70_000);
    assert_eq!(froms(&book), ["192.0.2.5", "192.0.2.6", "192.0.2.7"]);
}

// A process that ended.
fn dead_pid() -> i32 {
    let ran = ksp_base::exec::run_sync(
        "/bin/sh",
        &["-c", "echo $$"],
        &Env::from_process(),
        Duration::from_secs(30),
    );
    js::trim(&String::from_utf8(ran.unwrap().1).unwrap()).parse().unwrap()
}

fn parent_pid() -> u32 {
    std::os::unix::process::parent_id()
}

const MINE: fn() -> String = || js::stringify(&json!({"pid": std::process::id()}));

fn world() -> (Dir, String) {
    let dir = Dir::new("listen");
    fs::create_dir_all(dir.path("st/listen")).unwrap();
    let file = dir.path("st/listen/listen.json");
    (dir, file)
}

fn read(file: &str) -> Value {
    js::parse(&fs::read_to_string(file).unwrap()).unwrap()
}

fn claimed(file: &str) -> Result<Claim, String> {
    Claim::new(file, &MINE())
}

#[test]
fn a_claim_replaces_what_is_no_live_listener_and_goes_with_its_drop() {
    let (dir, file) = world();
    let folder = dir.path("st/listen");
    fs::remove_dir(&folder).unwrap();
    let claim = claimed(&file).unwrap();
    assert_eq!((mode_of(&folder), mode_of(&file)), (0o700, 0o600));
    let me = std::process::id();
    let another = format!("another ksproxy expose is listening (pid {me})");
    assert_eq!(claimed(&file).err(), Some(another.clone()));
    assert_eq!(live_listener(&dir.env()), i32::try_from(me).ok());
    drop(claim);
    assert!(names_in(&folder).is_empty());
    assert_eq!(live_listener(&dir.env()), None);
    let started = session::process_start_time(me as i32).unwrap();
    for text in [
        js::stringify(&json!({"version": 1, "pid": dead_pid(), "addresses": [], "clients": []})),
        js::stringify(&json!({"version": 1, "pid": me, "processStartedAt": started - 3_600_000})),
        "not json".into(),
        "null".into(),
        String::new(),
        r#"{"version":1,"pid":"x"}"#.into(),
    ] {
        fs::write(&file, &text).unwrap();
        let claim = claimed(&file).unwrap();
        assert_eq!(read(&file)["pid"], me, "{text}");
        assert_eq!(names_in(&folder), ["listen.json"], "the old file is removed");
        drop(claim);
    }
    // The same process with its own start time lives.
    fs::write(&file, js::stringify(&json!({"pid": me, "processStartedAt": started}))).unwrap();
    assert_eq!(claimed(&file).err(), Some(another));
    fs::remove_file(&file).unwrap();
    // A folder in the place of the file is moved aside too, and stays there.
    fs::create_dir_all(format!("{file}/inside")).unwrap();
    drop(claimed(&file).unwrap());
    let kept = names_in(&folder);
    let name = kept[0].strip_prefix(&format!("listen.json.{me}.")).unwrap();
    let random = name.strip_suffix(".old").unwrap();
    assert!(kept.len() == 1 && random.len() == 12, "{kept:?}");
    assert_eq!(names_in(&format!("{folder}/{}", kept[0])), ["inside"]);
}

#[test]
fn a_folder_that_cannot_be_made_is_an_error() {
    let dir = Dir::new("listen");
    fs::create_dir(dir.path("st")).unwrap();
    fs::write(dir.path("st/listen"), "a file in the way").unwrap();
    let file = dir.path("st/listen/listen.json");
    let error = claimed(&file).err().unwrap();
    let start = format!("cannot write {file}: ENOTDIR: not a directory, rename '{file}' -> '{file}.");
    assert!(error.starts_with(&start) && error.ends_with(".old'"), "{error}");
    let below = dir.path("st/listen/more/listen.json");
    let error = claimed(&below).err().unwrap();
    assert!(
        error.starts_with(&format!("cannot write {below}: ENOTDIR: ")),
        "{error}"
    );
    assert_eq!(fs::read_to_string(dir.path("st/listen")).unwrap(), "a file in the way");
}

// Two starts that find the same dead file: what the other does just before the rename of this one.
#[test]
fn of_two_starts_only_one_makes_the_claim() {
    let (dir, file) = world();
    let folder = dir.path("st/listen");
    let aside = format!("{file}.other.old");
    let dead = js::stringify(&json!({"version": 1, "pid": dead_pid()}));
    let live = js::stringify(&json!({"version": 1, "pid": parent_pid()}));
    let another = format!("another ksproxy expose is listening (pid {})", parent_pid());
    let claim = |rename: &dyn Fn(&str, &str) -> io::Result<()>| Claim::with(&file, &MINE(), rename);
    let missing = || Err(io::Error::from_raw_os_error(libc::ENOENT));

    // The other moved the dead file: this one claims.
    fs::write(&file, &dead).unwrap();
    let mine = claim(&|from, to| {
        fs::rename(from, &aside)?;
        fs::rename(from, to)
    });
    assert_eq!(read(&file)["pid"], std::process::id());
    drop(mine.unwrap());
    assert_eq!(names_in(&folder), ["listen.json.other.old"]);

    // The other moved it and made its claim already: refused, and that claim stays.
    fs::write(&file, &dead).unwrap();
    let taken = claim(&|from, _| {
        fs::rename(from, &aside)?;
        fs::write(from, &live)?;
        missing()
    });
    assert_eq!(taken.err(), Some(another.clone()));
    assert_eq!(fs::read_to_string(&file).unwrap(), live);

    // The same, but what is there then names no live listener.
    let failed = claim(&|from, _| {
        fs::write(from, &dead)?;
        missing()
    });
    // `live` is there at first: refused before any rename.
    assert_eq!(failed.err(), Some(another.clone()));
    fs::write(&file, &dead).unwrap();
    let failed = claim(&|from, _| {
        fs::write(from, &dead)?;
        missing()
    });
    let exists = format!("cannot write {file}: EEXIST: file already exists, open '{file}'");
    assert_eq!(failed.err(), Some(exists));
    assert_eq!(fs::read_to_string(&file).unwrap(), dead);

    // The other claimed between the check and the rename: what was moved is put back.
    let taken = claim(&|from, to| {
        fs::write(from, &live)?;
        fs::rename(from, to)
    });
    assert_eq!(taken.err(), Some(another));
    assert_eq!(fs::read_to_string(&file).unwrap(), live);
    assert_eq!(names_in(&folder), ["listen.json", "listen.json.other.old"]);

    // A rename that fails for another reason.
    fs::write(&file, &dead).unwrap();
    let error = claim(&|_, _| Err(io::Error::from_raw_os_error(libc::EACCES)))
        .err()
        .unwrap();
    assert!(
        error.starts_with(&format!("cannot write {file}: EACCES: permission denied, rename")),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), dead);
}

#[test]
fn a_claim_removes_only_its_own_file_and_writes_nothing_after_its_release() {
    let (dir, file) = world();
    let claim = claimed(&file).unwrap();
    let other = js::stringify(&json!({"pid": dead_pid()}));
    fs::write(&file, &other).unwrap();
    drop(claim);
    assert_eq!(fs::read_to_string(&file).unwrap(), other);
    fs::remove_file(&file).unwrap();

    let claim = claimed(&file).unwrap();
    claim.write(&js::stringify(&json!({"pid": std::process::id(), "n": 1})));
    assert_eq!((read(&file)["n"].as_u64(), mode_of(&file)), (Some(1), 0o600));
    claim.release();
    claim.write(&MINE());
    assert!(names_in(&dir.path("st/listen")).is_empty());

    // The folder is a file by now: a write that fails harms nothing.
    let claim = claimed(&file).unwrap();
    fs::remove_dir_all(dir.path("st/listen")).unwrap();
    fs::write(dir.path("st/listen"), "a file in the way").unwrap();
    claim.write(&MINE());
    drop(claim);
    assert_eq!(fs::read_to_string(dir.path("st/listen")).unwrap(), "a file in the way");
}

// Every short extension of a chunk and every short Transfer-Encoding, as Node takes them.
#[test]
fn the_words_of_a_chunked_body() {
    let read = |text: String| {
        let (mut parser, mut rest, mut parts) = (super::http::Parser::new(), text.as_bytes(), Vec::new());
        // The end of a body may need no byte.
        while let Ok((used, part)) = parser.next(rest) {
            rest = &rest[used..];
            match part {
                Some(part) => parts.push(part),
                None => break,
            }
        }
        let head = matches!(parts.first(), Some(super::http::Part::Head(_)));
        (head, matches!(parts.last(), Some(super::http::Part::End)))
    };
    let (mut taken, mut count) = (0, 0);
    for line in crate::common::random_lines("listen-words") {
        let whole = line["whole"].as_bool().unwrap();
        if let Some(text) = line["extension"].as_str() {
            let head = "POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
            assert_eq!(read(format!("{head}1{text}\r\nx\r\n0\r\n\r\n")).1, whole, "{text:?}");
        } else {
            let text = line["coding"].as_str().unwrap();
            let got = read(format!(
                "POST /mcp HTTP/1.1\r\nTransfer-Encoding: {text}\r\n\r\n0\r\n\r\n"
            ));
            assert_eq!(got, (line["head"].as_bool().unwrap(), whole), "{text:?}");
        }
        count += 1;
        taken += usize::from(whole);
    }
    assert_eq!((count, taken), (10_696, 191));
}

// 16 digits are a size, and one more does not wrap to a small one.
#[test]
fn the_size_of_a_chunk_has_64_bits() {
    let read = |size: &str| {
        let mut parser = super::http::Parser::new();
        let head = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
        assert!(matches!(parser.next(head), Ok((_, Some(super::http::Part::Head(_))))));
        parser.next(format!("{size}\r\nab").as_bytes()).map(|(used, _)| used)
    };
    for size in ["2", "1000000000000028", "ffffffffffffffff", "0000000000000000002"] {
        assert_eq!(read(size), Ok(size.len() + 4), "{size}");
    }
    for size in ["10000000000000028", "10000000000000002", "fffffffffffffffff"] {
        assert_eq!(read(size), Err(super::http::Bad::Request), "{size}");
    }
}

// Heads that a looser reader takes, and odd ones that Node takes too (asked of Node 24.24).
#[test]
fn heads_at_the_edge_of_the_grammar() {
    let read = |text: &str| {
        super::http::Parser::new()
            .next(text.as_bytes())
            .map(|(_, part)| part.is_some())
    };
    for text in [
        "POST / HTTP/1.1\nHost: a\n\n",
        "POST / HTTP/1.1\r\nHost: a\n\r\n",
        "POST / HTTP/1.1\r\nHost: a\r\n\n",
        "POST / HTTP/1.1\r\n\n",
        "POST / HTTP/1.1\r\nHost: a\r\n b\r\n\r\n",
        "POST / HTTP/1.1\r\nHost : a\r\n\r\n",
        "POST / HTTP/1.1\r\n: a\r\n\r\n",
        "POST / HTTP/1.1\r\nHost\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: a\u{1}\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: +1\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\nContent-Length: 1\r\n\r\n",
        "POST / HTTP/1.2\r\n\r\n",
        "post / HTTP/1.1\r\n\r\n",
        "POST /\u{e9} HTTP/1.1\r\n\r\n",
        "POST mcp HTTP/1.1\r\n\r\n",
        "\u{16}\u{3}\u{1}",
    ] {
        assert_eq!(read(text), Err(super::http::Bad::Request), "{text:?}");
    }
    for text in [
        "\r\n\n\rPOST / HTTP/1.1\r\n\r\n",
        "POST   /   HTTP/1.1\r\nHost:\t a \t\r\nX:\r\n\r\n",
        "GET /\r\n\r\n",
        "GET http://x@y:1/z?a HTTP/2.0\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n",
    ] {
        assert_eq!(read(text), Ok(true), "{text:?}");
    }
    assert_eq!(read("POST / HTTP/1.1\r\n"), Ok(false));
}

// test/listen.test.js, "clientBook: programs behind one address keep their own names, told apart by the User-Agent"
#[test]
fn programs_behind_one_address_keep_their_own_names() {
    let mut book = book(Limits::default());
    let from = "192.0.2.31";
    let mut call = |client: &str, program: &str| {
        book.named(from, client, program, T0);
        book.called(from, "shop", T0).0
    };
    assert_eq!(call("agent-a 1", "a/1"), "agent-a 1");
    assert_eq!(call("agent-b 2", "b/2"), "agent-b 2");
    assert_eq!(call("unknown", "a/1"), "agent-a 1");
    assert_eq!(call("unknown", "c/3"), "c/3", "a program that never gave a name");
    assert_eq!(call("unknown", "unknown"), "unknown", "neither a name nor a User-Agent");
    assert_eq!(call("unknown", "b/2"), "agent-b 2");
    assert_eq!(
        call("agent-b 3", "b/2"),
        "agent-b 3",
        "the newest name of a program counts"
    );
    // 20 programs are remembered for an address: the one that gave its name first is forgotten.
    for i in 0..19 {
        call(&format!("more {i}"), &format!("more/{i}"));
    }
    assert_eq!(call("unknown", "a/1"), "a/1");
    assert_eq!(call("unknown", "b/2"), "agent-b 3");
    assert_eq!(call("unknown", "more/18"), "more 18");
    // A name given again pushes out no other one.
    call("more 5", "more/5");
    assert_eq!(call("unknown", "b/2"), "agent-b 3");
    // The names belong to one address.
    book.named("192.0.2.32", "unknown", "b/2", T0);
    assert_eq!(book.called("192.0.2.32", "shop", T0).0, "b/2");
}

#[test]
fn an_initialize_is_named_by_its_client_info_and_any_other_request_by_its_meta() {
    let info = |name: &str| serde_json::json!({"name": name, "version": "1"});
    let message = |method: &str| {
        serde_json::json!({"method": method, "params": {"clientInfo": info("plain"),
            "_meta": {"io.modelcontextprotocol/clientInfo": info("meta")}}})
    };
    assert_eq!(named_by(&message("initialize")), "plain 1");
    assert_eq!(named_by(&message("ping")), "meta 1");
    let only = |method: &str, params: Value| named_by(&serde_json::json!({"method": method, "params": params}));
    let meta = serde_json::json!({"_meta": {"io.modelcontextprotocol/clientInfo": info("meta")}});
    assert_eq!(only("initialize", meta), "unknown");
    assert_eq!(
        only("ping", serde_json::json!({"clientInfo": info("plain")})),
        "unknown"
    );
}
