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
