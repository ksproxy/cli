// The number in the names that the tests make in the temporary folders, where the process id stood before: a system
// hands an id out again, and a folder that a run of another user left under it cannot be removed or written. This one
// is chosen at random by each test program. At its end, after a failed test too, what carries it is removed; only a
// program that is killed leaves it.
//
// Taken in with `include!` by the tests of every crate, so that nothing of the product knows of it.

static TAG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

/// Eight digits, the same for the whole run of this test program.
pub fn tag() -> u32 {
    *TAG.get_or_init(|| {
        // The keys of this hasher are random, without a crate for it.
        let random = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), std::process::id());
        // SAFETY: `atexit` keeps a function that takes and gives nothing.
        #[allow(unsafe_code)]
        unsafe {
            atexit(remove);
        }
        10_000_000 + u32::try_from(random % 90_000_000).unwrap_or_default()
    })
}

#[allow(unsafe_code)]
unsafe extern "C" {
    fn atexit(run: extern "C" fn()) -> std::ffi::c_int;
}

extern "C" fn remove() {
    let Some(tag) = TAG.get().map(ToString::to_string) else {
        return;
    };
    for folder in [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()] {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().contains(&tag) {
                // A link is removed, never what it leads to.
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    std::fs::remove_dir_all(entry.path()).ok();
                } else {
                    std::fs::remove_file(entry.path()).ok();
                }
            }
        }
    }
}
