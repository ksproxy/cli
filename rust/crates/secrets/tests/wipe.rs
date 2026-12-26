//! No copy of the passphrase of the store stays in the memory of the process once the store is open, as `start` keeps it.
//! The process searches its own memory for a marker that is typed as the passphrase.

#![cfg(target_os = "linux")]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::hint::black_box;
use std::sync::Arc;

use ksp_base::Env;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{StoreRead, Typed};
use ksp_secrets::vault_access::VaultAccess;

mod search;
use search::{MASK, Search};

// The marker, masked.
const MASKED: [u8; 24] = [
    0x2d, 0x33, 0x2a, 0x3f, 0x77, 0x37, 0x3b, 0x28, 0x31, 0x3f, 0x28, 0x77, 0x6b, 0x68, 0x69, 0x6e, 0x6f, 0x6c, 0x6d,
    0x62, 0x63, 0x6a, 0x2b, 0x20,
];

fn marker() -> String {
    let mut text = String::with_capacity(MASKED.len());
    text.extend(MASKED.iter().map(|byte| char::from(black_box(*byte) ^ black_box(MASK))));
    text
}

// How often the marker stands in the memory that this process can write.
fn copies(search: &mut Search) -> usize {
    let [found] = search.count([(1, &MASKED)]);
    found
}

fn store(env: &Env, answers: usize) -> VaultAccess {
    let typed = (0..answers).map(|_| Typed::Text(marker()));
    VaultAccess::new(env.clone(), Arc::new(StandInTerminal::new(typed))).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_copy_of_the_passphrase_stays_after_the_store_is_made_or_opened() {
    let folder = std::env::temp_dir().join(format!("ksp-wipe-{}", tmp_names::tag()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_str().unwrap().to_owned();
    let env: Env = [
        ("HOME", folder.clone()),
        ("KSPROXY_STATE_DIR", format!("{folder}/state")),
        // No keychain of this machine: a Mac has `security` under any HOME.
        ("KSPROXY_SECURITY", "/nonexistent/security".to_owned()),
        // No keychain program: the store gets a passphrase.
        ("PATH", folder.clone()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();

    let mut search = Search::new();
    // The search finds it while it is held. At least: the making of it may leave one more somewhere.
    let held = marker();
    let found = copies(black_box(&mut search));
    assert!(found >= 1, "the search itself: {found}");
    drop(black_box(held));

    let made = store(&env, 2);
    made.write("secret", "API_TOKEN", &"a-made-up-value".into())
        .await
        .unwrap();
    assert_eq!(copies(&mut search), 0, "after the store was made");

    let opened = store(&env, 1);
    let read = opened.read("secret", "API_TOKEN").await;
    assert!(matches!(read, StoreRead::Value { .. }));
    assert_eq!(copies(&mut search), 0, "after the store was opened");
    drop((made, opened));
    std::fs::remove_dir_all(&folder).ok();
}
