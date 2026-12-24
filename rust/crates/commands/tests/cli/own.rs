//! What the commands do with a kind of the owner. From test/own-kinds-inventory, own-kinds-start, own-kinds-review and
//! own-expose.

use crate::common::{Ran, World};
use serde_json::{Value, json};

const SECRET: &str = "OWN_KIND_TEST_SHOP_TOKEN";

// A program `shopctl` on the PATH, and an inventory with the kind `shop` and one target of ssh.
fn shop_world() -> World {
    let mut world = World::new();
    world.put("bin/shopctl", "#!/bin/sh\nexit 0\n");
    world.chmod("bin/shopctl", 0o755);
    let path = format!("{}:{}", world.at("bin"), world.env["PATH"]);
    world.env.insert("PATH".into(), path);
    world.env.insert(SECRET.into(), "a-value-long-enough".into());
    world.inventory(shop_inventory());
    world
}

fn shop_inventory() -> Value {
    json!({
        "kinds": {"shop": {"program": "shopctl", "label": "sh", "description": "the shop"}},
        "targets": {
            "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["df"]}],
            "shop": [{"name": "shop-eu", "description": "europe",
                "env": {"SHOP_TOKEN": {"from": "env", "key": SECRET}}, "allow": ["orders list"]}],
        },
    })
}

#[track_caller]
fn said(ran: &Ran, code: i32, out: &str, err: &str) {
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (code, out, err));
}

// `ksproxy status` reads the kinds of a session file: the label of an own kind on a target and on one without a record.
#[tokio::test(flavor = "multi_thread")]
async fn status_shows_the_label_of_an_own_kind_that_the_session_names() {
    let world = World::new();
    let session = json!({
        "version": 1, "pid": std::process::id(), "startedAt": "2026-11-20T00:00:00.000Z",
        "kinds": [{"name": "shop", "label": "sh"}],
        "selected": [{"kind": "shop", "name": "shop-eu"}, {"kind": "shop", "name": "shop-us"}],
        "targets": [{"kind": "shop", "name": "shop-eu", "state": "up"}],
    });
    ksp_base::session::write_session(&world.at("st/session"), &session).unwrap();
    let ran = world.run(&["status"]).await;
    let lines = ran.lines();
    // No call socket: a brokered target is down.
    assert_eq!(
        &lines[1..3],
        ["  down  sh    shop-eu", "  skipped sh    shop-us"],
        "{ran:?}"
    );
    assert_eq!(ran.code, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn check_list_and_validate_work_with_the_own_kind_of_the_inventory() {
    let mut world = shop_world();
    said(
        &world.run(&["check", "shop", "shop-eu", "orders", "list"]).await,
        0,
        "ALLOWED by rule: orders list\n",
        "",
    );
    let denied = world.run(&["check", "shop", "shop-eu", "orders", "delete"]).await;
    assert_eq!(denied.code, 1, "{denied:?}");
    assert!(denied.out.starts_with("DENIED: not on the allowlist"), "{denied:?}");
    let unknown = world.run(&["check", "shop", "nope", "x"]).await;
    said(&unknown, 2, "", "unknown shop target \"nope\"; known: shop-eu\n");
    let unknown = world.run(&["check", "shopp", "shop-eu", "x"]).await;
    assert_eq!(unknown.code, 2, "{unknown:?}");
    assert!(unknown.err.starts_with("usage: ksproxy check "), "{unknown:?}");

    said(
        &world.run(&["list", "shop"]).await,
        0,
        "project default\n  shop\n    shop-eu\n",
        "",
    );
    let all = world.run(&["list"]).await;
    assert!(all.out.ends_with("\n  ssh\n    web1\n  shop\n    shop-eu\n"), "{all:?}");
    let nothing = world.run(&["list", "shopp"]).await;
    assert_eq!(nothing.code, 2, "{nothing:?}");
    assert!(nothing.err.starts_with("unknown kind: shopp\n"), "{nothing:?}");

    let fine = world.run(&["validate"]).await;
    assert_eq!(fine.code, 0, "{fine:?}");
    assert!(fine.out.ends_with("2 of 2 targets OK, 0 warnings\n"), "{fine:?}");
    assert!(fine.out.contains("loaded, 2 targets"), "{fine:?}");
    world.env.remove(SECRET);
    let missing = world.run(&["validate"]).await;
    assert_eq!(missing.code, 1, "{missing:?}");
    let line = missing.out.lines().find(|line| line.contains("shop-eu")).unwrap();
    assert!(line.contains(SECRET) && !line.contains("no credentials"), "{line}");
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_opens_and_checks_a_target_of_an_own_kind() {
    let world = shop_world();
    let ran = world.run(&["doctor", "shop-eu"]).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    let line = ran.out.lines().find(|line| line.contains(" shop-eu ")).unwrap();
    assert!(line.contains(" sh ") && line.contains(" OK "), "{ran:?}");
    let unknown = world.run(&["doctor", "nope"]).await;
    assert!(unknown.out.contains("known targets: web1, shop-eu"), "{unknown:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn list_of_an_own_kind_leaves_out_a_project_without_it() {
    let world = shop_world();
    world.project("plain", json!({"targets": {"ssh": []}}));
    said(
        &world.run(&["list", "shop"]).await,
        0,
        "project default\n  shop\n    shop-eu\n",
        "",
    );
    // A project whose kind has no target says so.
    world.inventory(json!({"kinds": {"dns": {"program": "shopctl"}}}));
    said(&world.run(&["list", "dns"]).await, 0, "no dns targets\n", "");
    // A file that does not load: its error, not the usage, also for a word that no other file has.
    world.project("plain", json!({"kinds": "x"}));
    let broken = world.run(&["list", "shopp"]).await;
    said(&broken, 1, "", "project plain: inventory: kinds: must be an object\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_with_no_inventory_file_or_one_that_does_not_load() {
    let world = shop_world();
    world.inventory(json!({"kinds": "x"}));
    let broken = world.run(&["check", "shop", "shop-eu", "x"]).await;
    said(&broken, 2, "", "inventory: kinds: must be an object\n");
    std::fs::remove_file(world.at("cfg/inventory.json")).unwrap();
    let missing = world.run(&["check", "shop", "shop-eu", "x"]).await;
    assert!(missing.err.starts_with("usage: ksproxy check "), "{missing:?}");
    let listed = world.run(&["list", "shop"]).await;
    assert!(listed.err.starts_with("unknown kind: shop\n"), "{listed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_of_a_reviewed_target_of_an_own_kind_says_that_a_session_asks_the_reviewer() {
    let world = shop_world();
    world.inventory(json!({
        "reviewers": {"r": {"baseUrl": "https://review.example.com/v1", "model": "m"}},
        "kinds": {"shop": {"program": "shopctl"}},
        "targets": {"shop": [{"name": "shop-eu", "allow": ["orders list"],
            "review": {"reviewer": "r", "policy": "reads only"}}]},
    }));
    let ran = world.run(&["check", "shop", "shop-eu", "orders", "show"]).await;
    said(
        &ran,
        1,
        "NOT ON THE ALLOWLIST: a running session asks reviewer \"r\"\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn expose_shows_the_usage_for_a_word_that_is_no_kind_of_the_project() {
    let world = shop_world();
    let ran = world.run(&["expose", "default/shopp", "--listen", "127.0.0.1:0"]).await;
    assert_eq!(ran.code, 2, "{ran:?}");
    assert!(
        ran.err.starts_with("default/shopp: shopp is no kind of target\nUsage:"),
        "{ran:?}"
    );
}

// test/own-doc.test.js: every sample call of docs/kinds/own.md is decided as the page says.
#[tokio::test(flavor = "multi_thread")]
async fn every_sample_call_of_the_page_of_own_kinds_is_decided_as_the_page_says() {
    let page = include_str!("../../../../../docs/kinds/own.md");
    let mut count = 0;
    let parts = page.split("\n**Read").skip(1);
    for part in parts {
        let inventory = part
            .split("```json\n")
            .nth(1)
            .and_then(|block| block.split("\n```").next());
        let world = shop_world();
        world.put("cfg/inventory.json", inventory.unwrap());
        for line in part.lines() {
            let allowed = line.starts_with("- **Allowed:** `");
            if !allowed && !line.starts_with("- **Refused:** `") {
                continue;
            }
            count += 1;
            let sample = line.split('`').nth(1).unwrap();
            let words: Vec<&str> = sample.split(' ').collect();
            assert_eq!(words[..2], ["ksproxy", "check"], "{sample}");
            let ran = world.run(&words[1..]).await;
            assert_eq!(ran.code, i32::from(!allowed), "{sample}\n{ran:?}");
        }
    }
    assert_eq!(count, 4);
}
