use super::*;
use crate::answers;

#[test]
fn widen_no_proxy_answers_as_node() {
    answers::check("kinds.engines.http", "widenNoProxy", |a| {
        Ok(widen_no_proxy(a[0].as_str().ok_or("no value")?).into())
    });
}

// test/http-transport.test.js
#[test]
fn widen_no_proxy_gives_node_the_reading_that_fetch_had() {
    for (value, want) in [
        ("corp.example.com", "corp.example.com,.corp.example.com"),
        ("LOCALHOST", "LOCALHOST,.LOCALHOST"),
        (" a.example , ,b.example:8080 ", "a.example,.a.example,b.example:8080"),
        (
            "*.b.example:8080,.c.example:8080,*:8080",
            "*.b.example:8080,b.example:8080,.c.example:8080,c.example:8080,*:8080",
        ),
        (
            "192.0.2.10,192.0.2.11:8080,2001:db8::1,::1",
            "192.0.2.10,192.0.2.11:8080,2001:db8::1,::1",
        ),
        ("", ""),
        (
            "a.example b.example\tc.example\n.d.example",
            "a.example,.a.example,b.example,.b.example,c.example,.c.example,.d.example",
        ),
        (".a.example,*.b.example,*", ".a.example,*.b.example,b.example,*"),
        ("*.192.0.2.10", "*.192.0.2.10,192.0.2.10"),
        ("[::1],[2001:db8::1]", "[::1],::1,[2001:db8::1],2001:db8::1"),
        ("[::1]:12345", "[::1]:12345,::1:12345"),
        (
            "[2001:db8:1:2:3:4:5:6]:8080",
            "[2001:db8:1:2:3:4:5:6]:8080,2001:db8:1:2:3:4:5:6:8080",
        ),
        ("[::1]:8080", "[::1]:8080"),
        ("[web1],[::1]x,[::1", "[web1],[::1]x,[::1"),
        ("fe80::1%eth0", "fe80::1%eth0"),
        ("[fe80::1%eth0]", "[fe80::1%eth0],fe80::1%eth0"),
        (" ", " "),
        (" , ", " , "),
        ("\t", "\t"),
        (",", ","),
    ] {
        assert_eq!(widen_no_proxy(value), want, "{value:?}");
    }
}

/// Random variables and addresses with what Node does: tests/data/make-http-proxy-cases.mjs.
#[test]
fn a_proxy_is_chosen_and_its_login_hidden_as_node_does() {
    use std::io::Read as _;
    let file = std::env::var("KSP_HTTP_PROXY_CASES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/http-proxy-cases.json.gz").to_owned());
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    let cases = crate::js::parse(&text).unwrap();
    let mut odd = Vec::new();
    let mut count = 0;
    for case in cases.as_array().unwrap() {
        count += 1;
        let mut env: crate::Env = case[0]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
            .collect();
        env.insert("NODE_USE_ENV_PROXY".into(), "1".into());
        let proxies = Proxies::from_env(&env);
        let host = case[2].as_str().unwrap();
        let chosen = proxies.choose(case[1] == true, host, case[3].as_u64().unwrap() as u16);
        let got = match chosen {
            Ok(None) => serde_json::Value::Null,
            Ok(Some(proxy)) => serde_json::json!([proxy.tls, proxy.host, proxy.port, proxy.authorization]),
            Err(Unusable) => "error".into(),
        };
        let forms = serde_json::Value::from(proxies.login_forms());
        let bracketed = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        let no_proxy = env.get("no_proxy").or(env.get("NO_PROXY")).map_or("", String::as_str);
        let port = case[3].as_u64().unwrap() as u16;
        // What Node 24 keeps from the proxy is kept from it. Rust may keep more, as Node 26 does: only for the forms
        // of an entry or a host that 24 did not read.
        let mine = fetch_goes_direct(no_proxy, &js::lower(&bracketed), port);
        let newer = no_proxy.contains(['*', '[']) || no_proxy.contains("::") || host.ends_with('.') || {
            no_proxy
                .split([',', ' '])
                .any(|entry| entry.ends_with('.') || entry.contains(".:"))
        };
        if mine != (case[6] == true) && !(mine && newer) {
            odd.push(format!("{case}: fetch differs"));
        }
        if got != case[4] || forms != case[5] {
            odd.push(format!("{case} gave {got} {forms}"));
        }
    }
    assert!(count >= 4000);
    assert!(odd.is_empty(), "{} differ: {:?}", odd.len(), &odd[..odd.len().min(5)]);
}

#[test]
fn without_the_switch_of_node_no_proxy_is_used() {
    let env = |list: &[(&str, &str)]| -> crate::Env {
        list.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect()
    };
    let proxy = ("http_proxy", "http://proxy.example.com:1");
    let chosen = |list: &[(&str, &str)]| {
        Proxies::from_env(&env(list))
            .choose(false, "web1", 80)
            .ok()
            .flatten()
            .is_some()
    };
    assert!(!chosen(&[proxy]));
    assert!(!chosen(&[proxy, ("NODE_USE_ENV_PROXY", "0")]));
    assert!(chosen(&[proxy, ("NODE_USE_ENV_PROXY", "1")]));
    assert!(chosen(&[proxy, ("NODE_OPTIONS", "--no-warnings --use-env-proxy")]));
    assert!(Proxies::from_env(&env(&[proxy])).login_forms().is_empty());
}

// Review 41c: the last of the two options counts, and it counts before the variable.
#[test]
fn the_switch_of_the_proxy_is_read_as_node_reads_its_options() {
    let on = |variable: Option<&str>, options: &str| {
        let mut env: crate::Env = [("http_proxy", "http://proxy.example.com:1"), ("NODE_OPTIONS", options)]
            .iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect();
        if let Some(value) = variable {
            env.insert("NODE_USE_ENV_PROXY".into(), value.into());
        }
        Proxies::from_env(&env)
            .choose(false, "web1", 80)
            .ok()
            .flatten()
            .is_some()
    };
    assert!(!on(Some("1"), "--no-use-env-proxy"));
    assert!(!on(Some("1"), "--use-env-proxy --no-use-env-proxy"));
    assert!(on(Some("0"), "--no-use-env-proxy --use-env-proxy"));
    assert!(on(None, "--use_env_proxy"));
    assert!(!on(Some("1"), "--no_use_env_proxy"));
    assert!(on(None, "\"--use-env-proxy\" --no-warnings"));
    assert!(!on(Some("1"), "\"--no-use-env-proxy\""));
    assert!(on(Some("1"), "--title=x"));
    assert!(!on(None, "--title=--use-env-proxy"));
}

// Node 26 keeps more hosts from the proxy than Node 24: a host that the owner keeps from it must not go to it.
#[test]
fn a_host_that_node_26_keeps_from_the_proxy_does_not_go_to_it() {
    for (entry, host) in [
        ("*,x", "web1.example.com"),
        ("x *", "web1.example.com"),
        ("* ", "web1.example.com"),
        (".*", "web1.example.com"),
        ("*.*", "web1.example.com"),
        ("example.com.", "web1.example.com"),
        (".example.com.", "web1.example.com"),
        (".example.com", "web1.example.com."),
        ("[example.com]", "example.com"),
        ("2001:db8::1", "[2001:db8::1]"),
        ("example.com.:80", "web1.example.com."),
        // What Node 24 keeps from it stays so: an address in brackets with its port.
        ("[2001:db8::1]:80", "[2001:db8::1]"),
        // Under the name it covers as before; Node 24 alone takes the name itself in these two.
        ("*.web1.", "a.web1"),
        ("*.web1", "web1"),
        ("*.web1.", "web1."),
    ] {
        assert!(fetch_goes_direct(entry, host, 80), "{entry:?} {host}");
    }
    for (entry, host) in [
        ("example.com..", "web1.example.com"),
        ("example.com.:81", "web1.example.com"),
        ("[2001:db8::1]:81", "[2001:db8::1]"),
        ("2001:db8::2", "[2001:db8::1]"),
        ("db8::1", "[2001:db8::1]"),
        ("x*", "web1.example.com"),
        // An entry that begins with "*." never covers the name itself in Node 26, also with a dot or an address.
        ("*.web1.", "web1"),
        ("*.web1.:80", "web1"),
        ("*.2001:db8::1", "[2001:db8::1]"),
    ] {
        assert!(!fetch_goes_direct(entry, host, 80), "{entry:?} {host}");
    }
}

// What Node 26.15.1, the Node of the released program, says when it stops at its start.
#[test]
fn a_proxy_address_that_stops_node_at_its_start_stops_here_with_its_words() {
    const SCHEME: &str = "Invalid URL protocol: the URL must start with `http:` or `https:`.";
    let said = |variables: &[(&str, &str)]| {
        let mut env: crate::Env = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        env.insert("NODE_USE_ENV_PROXY".into(), "1".into());
        stops_at_start(&env)
    };
    for name in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy"] {
        assert_eq!(said(&[(name, "proxy:3128")]).as_deref(), Some(SCHEME), "{name}");
        assert_eq!(said(&[(name, "")]), None, "{name}");
    }
    for (address, words) in [
        ("localhost:3128", SCHEME),
        ("ftp://proxy:3128", SCHEME),
        ("u:pw@proxy", SCHEME),
        ("proxy", "Invalid URL"),
        ("127.0.0.1:3128", "Invalid URL"),
        (":3128", "Invalid URL"),
        ("3128", "Invalid URL"),
        ("//proxy:3128", "Invalid URL"),
        ("http://", "Invalid proxy URL: http://"),
        ("http://:3128", "Invalid proxy URL: http://:3128"),
        ("http://proxy:99999", "Invalid proxy URL: http://proxy:99999"),
        ("proxy\n", "Invalid proxy URL: proxy\n"),
        (
            "http://u:secretpw@pro xy",
            "Invalid proxy URL: http://[redacted]@pro xy",
        ),
        ("http://a@b:secret@pro xy/x@y", "Invalid proxy URL: http://[redacted]@y"),
        ("http://u:secretpw@proxy\n", "Invalid proxy URL: http://proxy/"),
        ("http://%zz@proxy", "URI malformed"),
        ("HTTP://%zz:pw@proxy", "URI malformed"),
        ("HTTP://%zz@proxy", "URI malformed"),
        ("HTTP://%zz@proxy/path", "URI malformed"),
        ("socks://%zz@proxy", "URI malformed"),
        ("ftp://%zz@proxy", "URI malformed"),
        ("http://proxy/path", "invalid url"),
        ("http://proxy?a", "invalid url"),
        ("http://proxy#a", "invalid url"),
    ] {
        assert_eq!(said(&[("HTTP_PROXY", address)]).as_deref(), Some(words), "{address:?}");
    }
    for address in [
        "http://proxy:3128",
        "https://proxy",
        "HTTP://proxy",
        "http:proxy",
        " http://proxy ",
        "http://proxy/",
        "http://proxy?",
        "http://u@proxy",
        "HTTP://:%zz@proxy",
        "socks://:%zz@proxy",
        "socks5://proxy:1080",
        "socks://proxy",
    ] {
        assert_eq!(said(&[("HTTP_PROXY", address)]), None, "{address:?}");
        assert_eq!(said(&[("HTTPS_PROXY", address)]), None, "{address:?}");
    }
    // An empty lower-case name: `fetch` takes it as no proxy, the agents of http and https take the upper-case one.
    assert_eq!(said(&[("http_proxy", ""), ("HTTP_PROXY", "proxy:3128")]), None);
    assert_eq!(
        said(&[("http_proxy", ""), ("HTTP_PROXY", "http://")]).as_deref(),
        Some("Invalid proxy URL: http://")
    );
    assert_eq!(
        said(&[("https_proxy", ""), ("HTTPS_PROXY", "http://")]).as_deref(),
        Some("Invalid proxy URL: http://")
    );
    assert_eq!(said(&[("https_proxy", ""), ("HTTPS_PROXY", "proxy")]), None);
    // A lower-case name that is set counts before a bad upper-case one.
    assert_eq!(said(&[("http_proxy", "http://proxy"), ("HTTP_PROXY", "nope")]), None);
    // The http proxy is read before the https proxy.
    let both = [("HTTP_PROXY", "ftp://x"), ("HTTPS_PROXY", "nope")];
    assert_eq!(said(&both).as_deref(), Some(SCHEME));
    // Without the switch Node reads none of them.
    let off: crate::Env = [("HTTP_PROXY".to_owned(), "proxy:3128".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(stops_at_start(&off), None);
}

// The login that `fetch` of Node 26.15.1, the Node of the released program, sends to a proxy: one with a user name.
// The agents of `http` send a password alone too.
#[test]
fn fetch_sends_a_proxy_login_only_when_it_has_a_user_name() {
    for (login, fetch, http) in [
        ("", None, None),
        ("u@", Some("u:"), Some("u:")),
        ("u:@", Some("u:"), Some("u:")),
        (":pw@", None, Some(":pw")),
        ("u:pw@", Some("u:pw"), Some("u:pw")),
        ("@", None, None),
        (":@", None, None),
        ("us%40er@", Some("us@er:"), Some("us@er:")),
        (":p%40@", None, Some(":p@")),
    ] {
        let env: crate::Env = [
            ("NODE_USE_ENV_PROXY".to_owned(), "1".to_owned()),
            ("HTTP_PROXY".to_owned(), format!("http://{login}proxy:3128")),
        ]
        .into_iter()
        .collect();
        let proxies = Proxies::from_env(&env);
        let sent = |login: &str| format!("Basic {}", crate::js::base64_encode(login.as_bytes()));
        let got = proxies.choose_for_fetch(false, "web1", 80).ok().flatten().unwrap();
        assert_eq!(got.authorization, fetch.map(sent), "fetch {login:?}");
        let got = proxies.choose(false, "web1", 80).ok().flatten().unwrap();
        assert_eq!(got.authorization, http.map(sent), "http {login:?}");
    }
}

// Node 26.15.1 reads nothing of a login without a user name, so a bad escape in its password fails no request.
#[test]
fn fetch_does_not_decode_a_password_that_it_leaves_out() {
    let env: crate::Env = [
        ("NODE_USE_ENV_PROXY".to_owned(), "1".to_owned()),
        ("HTTP_PROXY".to_owned(), "HTTP://:%zz@proxy:3128".to_owned()),
    ]
    .into_iter()
    .collect();
    assert_eq!(stops_at_start(&env), None);
    let got = Proxies::from_env(&env).choose_for_fetch(false, "web1", 80);
    let got = got.ok().flatten().expect("the request goes to the proxy");
    assert_eq!((got.host.as_str(), got.port, got.authorization), ("proxy", 3128, None));
}
