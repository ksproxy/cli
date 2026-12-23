//! No copy of the passphrase of the store stays in the memory of the process once the store is open, as `start` keeps it.
//! The process searches its own memory for a marker that is typed as the passphrase.

#![cfg(target_os = "linux")]

use std::fs::File;
use std::hint::black_box;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use ksp_base::Env;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{StoreRead, Typed};
use ksp_secrets::vault_access::VaultAccess;

// The marker with each byte XOR MASK: the text itself stands nowhere in the program.
const MASK: u8 = 0x5a;
const MASKED: [u8; 24] = [
    0x2d, 0x33, 0x2a, 0x3f, 0x77, 0x37, 0x3b, 0x28, 0x31, 0x3f, 0x28, 0x77, 0x6b, 0x68, 0x69, 0x6e, 0x6f, 0x6c, 0x6d,
    0x62, 0x63, 0x6a, 0x2b, 0x20,
];

fn marker() -> String {
    let mut text = String::with_capacity(MASKED.len());
    text.extend(MASKED.iter().map(|byte| char::from(black_box(*byte) ^ black_box(MASK))));
    text
}

// How often the marker stands in the memory that this process can write. It builds no copy of it.
fn copies() -> usize {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let mut memory = File::open("/proc/self/mem").unwrap();
    let mut piece = vec![0_u8; 1 << 16];
    let mut found = 0;
    for line in maps.lines() {
        let mut words = line.split(' ');
        let (range, modes) = (words.next().unwrap(), words.next().unwrap());
        if !modes.starts_with("rw") {
            continue;
        }
        let (from, to) = range.split_once('-').unwrap();
        let mut at = u64::from_str_radix(from, 16).unwrap();
        let to = u64::from_str_radix(to, 16).unwrap();
        while at < to {
            // Pieces overlap, so that a marker that lies across two is found, once.
            let length = usize::try_from(to - at).unwrap_or(usize::MAX).min(piece.len());
            let Some(piece) = piece.get_mut(..length) else { break };
            if memory.seek(SeekFrom::Start(at)).is_err() || memory.read_exact(piece).is_err() {
                break;
            }
            found += piece
                .windows(MASKED.len())
                .filter(|window| window.iter().zip(MASKED).all(|(byte, masked)| byte ^ MASK == masked))
                .count();
            if at + (length as u64) >= to {
                break;
            }
            at += (length - MASKED.len() + 1) as u64;
        }
    }
    found
}

fn store(env: &Env, answers: usize) -> VaultAccess {
    let typed = (0..answers).map(|_| Typed::Text(marker()));
    VaultAccess::new(env.clone(), Arc::new(StandInTerminal::new(typed))).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_copy_of_the_passphrase_stays_after_the_store_is_made_or_opened() {
    let folder = std::env::temp_dir().join(format!("ksp-wipe-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_str().unwrap().to_owned();
    let env: Env = [
        ("HOME", folder.clone()),
        ("KSPROXY_STATE_DIR", format!("{folder}/state")),
        // No keychain program: the store gets a passphrase.
        ("PATH", folder.clone()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();

    // The search finds it while it is held.
    let held = marker();
    assert_eq!(copies(), 1, "the search itself");
    drop(held);

    let made = store(&env, 2);
    made.write("secret", "API_TOKEN", &"a-made-up-value".into())
        .await
        .unwrap();
    assert_eq!(copies(), 0, "after the store was made");

    let opened = store(&env, 1);
    let read = opened.read("secret", "API_TOKEN").await;
    assert!(matches!(read, StoreRead::Value { .. }));
    assert_eq!(copies(), 0, "after the store was opened");
    drop((made, opened));
    std::fs::remove_dir_all(&folder).ok();
}
