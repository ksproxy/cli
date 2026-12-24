//! The lock of the page process. What the page may read is named here and nowhere else.

use std::alloc::{GlobalAlloc, Layout, System};
use std::os::unix::fs::DirBuilderExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use ksp_base::Env;
use ksp_base::js::path;
use ksp_base::local_folder::{is_inside, realish};
use ksp_base::paths::{self, PLATFORM};

/// What the page may do, as paths of the system.
pub(crate) struct Wish {
    /// Folders that may be read, with all in them, a folder made later too.
    pub folders: Vec<String>,
    /// Single files that may be read.
    pub files: Vec<String>,
    /// The folders of the control sockets of the running starts.
    pub sockets: Vec<String>,
}

// What Node takes no escape for in a flag of its permissions. The lock takes any name, but the page is refused as there.
fn unsafe_name(path: &str) -> bool {
    path.contains([',', '*'])
}

/// The wish of the page for this environment; None where a folder of it cannot be said.
pub(crate) fn wish(env: &Env) -> Option<Wish> {
    let config = path::resolve(&[&paths::config_dir(env).ok()?]).ok()?;
    let state = path::resolve(&[&paths::root_state_dir(env).ok()?]).ok()?;
    let mut folders = vec![path::join(&[&config, "projects"])];
    folders.extend(["session", "logs", "p", "listen"].map(|name| path::join(&[&state, name])));
    Some(Wish {
        folders,
        files: vec![path::join(&[&config, "inventory.json"])],
        sockets: ["s", "p"].map(|name| path::join(&[&state, name])).into(),
    })
}

/// Why the page may not have this wish, or None: the reasons of src/web/process.js. `code` is the folder of the code of a
/// Node of which `src` and `package.json` were read, None for a program file.
pub(crate) fn refusal(env: &Env, code: Option<&str>) -> Option<&'static str> {
    const STORE: &str = "the store would be readable";
    let vault = paths::vault_dir(env).ok().and_then(|dir| path::resolve(&[&dir]).ok());
    let (Some(wish), Some(vault)) = (wish(env), vault) else {
        // A folder that cannot be said is a folder that cannot be kept out.
        return Some(STORE);
    };
    let in_code = |name: &str| code.map(|code| path::join(&[code, name]));
    let folders: Vec<String> = in_code("src").into_iter().chain(wish.folders).collect();
    let files: Vec<String> = in_code("package.json").into_iter().chain(wish.files).collect();
    if folders.iter().chain(&files).any(|path| unsafe_name(path)) {
        return Some("a folder name holds a comma or a star");
    }
    // Each path as written and as it really is.
    let spell = |p: &str| -> Vec<String> { std::iter::once(p.to_owned()).chain(realish(p, PLATFORM)).collect() };
    let store = spell(&vault);
    let folded = paths::is_case_insensitive(PLATFORM);
    let near = |p: &str, folder: bool| {
        spell(p).iter().any(|one| {
            store
                .iter()
                .any(|s| is_inside(one, s, folded) || (folder && is_inside(s, one, folded)))
        })
    };
    let readable = folders.iter().any(|dir| near(dir, true)) || files.iter().any(|file| near(file, false));
    readable.then_some(STORE)
}

/// Makes the folders of the wish that are not there, the state folder with those above it: the lock of Linux knows what
/// is there, not a name, so one that is made later could not be read. The side of `start` calls it before it starts the
/// page, which writes nothing itself. What cannot be made is left.
pub(crate) fn prepare(env: &Env) {
    let Some(wish) = wish(env) else {
        return;
    };
    // The first start ever has no state folder yet.
    if let Ok(state) = paths::root_state_dir(env) {
        paths::ensure_dir(&state).ok();
    }
    for folder in wish.folders.iter().chain(&wish.sockets) {
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700).create(folder).ok();
    }
}

/// Locks this process for good: from here on it reads what the wish of `env` names, takes connections at `port`, which
/// it listens on already, and asks the control sockets; it writes nothing, starts no program and no process, and
/// makes no network connection. Unix sockets of the owner's user it can reach (see rust/DIFFERENCES.md). The error says
/// why the system cannot do it; then there is no page. **No thread but the calling one may exist:** the lock of Linux
/// binds the calling thread and those that it starts.
pub(crate) fn lock(env: &Env, port: u16) -> Result<(), String> {
    let wish = wish(env).ok_or("a folder that cannot be said")?;
    // The zone of the local time is in files that the lock does not allow.
    ksp_base::time::local(ksp_base::time::now_ms());
    system::lock(&wish, port)
}

#[cfg(target_os = "linux")]
mod system {
    use std::collections::BTreeMap;

    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, LandlockStatus, PathBeneath, PathFd, Ruleset,
        RulesetAttr, RulesetCreatedAttr, Scope,
    };
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };

    use super::Wish;

    // The newest version of Landlock that is asked for; what a kernel does not know of it is left out.
    const NEWEST: ABI = ABI::V9;

    pub(super) fn lock(wish: &Wish, _port: u16) -> Result<(), String> {
        files(wish).map_err(|error| format!("landlock: {error}"))?;
        calls().map_err(|error| format!("seccomp: {error}"))
    }

    // Landlock: files, network and the sockets without a file. The files, which Linux 5.13 knows, must work.
    fn files(wish: &Wish) -> Result<(), Box<dyn std::error::Error>> {
        let mut rules = Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::from_all(ABI::V1))?
            .set_compatibility(CompatLevel::BestEffort)
            .handle_access(AccessFs::from_all(NEWEST))?
            .handle_access(AccessNet::from_all(NEWEST))?
            // Not Scope::Signal: it refuses signal 0 too, which asks whether another start lives. seccomp has the signals.
            .scope(Scope::AbstractUnixSocket)?
            .create()?;
        let folders = wish
            .folders
            .iter()
            .map(|path| (path, AccessFs::ReadFile | AccessFs::ReadDir));
        let files = wish.files.iter().map(|path| (path, AccessFs::ReadFile.into()));
        // Since Linux 7.1 Landlock also names the sockets that may be asked; an older kernel leaves this out.
        let sockets = wish.sockets.iter().map(|path| (path, AccessFs::ResolveUnix.into()));
        for (path, access) in folders.chain(files).chain(sockets) {
            // What is not there cannot be named.
            let Ok(found) = PathFd::new(path) else {
                continue;
            };
            rules = rules.add_rule(PathBeneath::new(found, access))?;
        }
        match rules.restrict_self()?.landlock {
            LandlockStatus::Available { .. } => Ok(()),
            other => Err(format!("{other:?}").into()),
        }
    }

    // seccomp: the system calls that the page never needs answer EPERM.
    fn calls() -> Result<(), Box<dyn std::error::Error>> {
        let condition = |arg, len, op, value| SeccompCondition::new(arg, len, op, value);
        let one = |condition| SeccompRule::new(vec![condition]);
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
        let whole = [
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_io_uring_setup,
            libc::SYS_bpf,
            libc::SYS_openat2,
            libc::SYS_memfd_create,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_truncate,
            libc::SYS_ftruncate,
            libc::SYS_mkdirat,
            libc::SYS_unlinkat,
            libc::SYS_renameat2,
            libc::SYS_linkat,
            libc::SYS_symlinkat,
            libc::SYS_mknodat,
            libc::SYS_fchmod,
            libc::SYS_fchmodat,
            libc::SYS_fchownat,
            libc::SYS_fchown,
            libc::SYS_utimensat,
            libc::SYS_setxattr,
            libc::SYS_lsetxattr,
            libc::SYS_fsetxattr,
            libc::SYS_removexattr,
            libc::SYS_lremovexattr,
            libc::SYS_fremovexattr,
            libc::SYS_tkill,
            libc::SYS_rt_sigqueueinfo,
            libc::SYS_rt_tgsigqueueinfo,
            libc::SYS_pidfd_send_signal,
            libc::SYS_renameat,
            // fchmodat2, setxattrat, removexattrat: not in every libc crate.
            452,
            463,
            466,
        ];
        for call in whole {
            rules.insert(call, Vec::new());
        }
        // The older calls, which arm64 does not have.
        #[cfg(target_arch = "x86_64")]
        for call in [
            libc::SYS_fork,
            libc::SYS_vfork,
            libc::SYS_creat,
            libc::SYS_mkdir,
            libc::SYS_rmdir,
            libc::SYS_unlink,
            libc::SYS_rename,
            libc::SYS_link,
            libc::SYS_symlink,
            libc::SYS_mknod,
            libc::SYS_chmod,
            libc::SYS_chown,
            libc::SYS_lchown,
            libc::SYS_utime,
            libc::SYS_utimes,
            libc::SYS_futimesat,
        ] {
            rules.insert(call, Vec::new());
        }
        // Opened for reading only.
        for bits in [libc::O_WRONLY, libc::O_RDWR, libc::O_CREAT, libc::O_TRUNC] {
            let bits = u64::from(bits.unsigned_abs());
            let set = |arg| condition(arg, SeccompCmpArgLen::Dword, SeccompCmpOp::MaskedEq(bits), bits);
            rules.entry(libc::SYS_openat).or_default().push(one(set(2)?)?);
            #[cfg(target_arch = "x86_64")]
            rules.entry(libc::SYS_open).or_default().push(one(set(1)?)?);
        }
        // Threads, but no process.
        let thread = u64::from(libc::CLONE_THREAD.unsigned_abs());
        let no_thread = condition(0, SeccompCmpArgLen::Qword, SeccompCmpOp::MaskedEq(thread), 0)?;
        rules.insert(libc::SYS_clone, vec![one(no_thread)?]);
        // Sockets of this machine's files only: the control socket of another start is asked whether it lives.
        let local = u64::from(libc::AF_UNIX.unsigned_abs());
        for call in [libc::SYS_socket, libc::SYS_socketpair] {
            let other = condition(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Ne, local)?;
            rules.insert(call, vec![one(other)?]);
        }
        // Signal 0 asks whether a process lives; every other one is refused.
        rules.insert(
            libc::SYS_kill,
            vec![one(condition(1, SeccompCmpArgLen::Dword, SeccompCmpOp::Ne, 0)?)?],
        );
        // And a signal to a thread only of this process, which ends itself that way.
        let own = u64::from(std::process::id());
        rules.insert(
            libc::SYS_tgkill,
            vec![one(condition(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Ne, own)?)?],
        );
        // Nor may the kernel send one for a file of this process to another: who gets such signals, and which, is not
        // set (F_SETOWN, F_SETSIG, F_SETOWN_EX; FIOSETOWN, SIOCSPGRP).
        for (call, commands) in [
            (libc::SYS_fcntl, [8, 10, 15].as_slice()),
            // And the flags of a file, which opening for reading is enough to set: FS_IOC_SETFLAGS of both widths and
            // FS_IOC_FSSETXATTR.
            (
                libc::SYS_ioctl,
                &[0x8901, 0x8902, 0x4008_6602, 0x4004_6602, 0x401c_5820],
            ),
        ] {
            for command in commands {
                let is = condition(1, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, *command)?;
                rules.entry(call).or_default().push(one(is)?);
            }
        }
        // Nothing of another process is changed: its limits (one of them kills it), where and when it runs, its
        // priority. Each of these calls takes 0 for this process, which stays.
        for (call, pid) in [
            (libc::SYS_prlimit64, 0),
            (libc::SYS_sched_setaffinity, 0),
            (libc::SYS_sched_setscheduler, 0),
            (libc::SYS_sched_setparam, 0),
            (libc::SYS_sched_setattr, 0),
            // setpriority names what `who` is first: a process (0), a group or a user.
            (libc::SYS_setpriority, 0),
            (libc::SYS_setpriority, 1),
        ] {
            let other = condition(pid, SeccompCmpArgLen::Dword, SeccompCmpOp::Ne, 0)?;
            rules.entry(call).or_default().push(one(other)?);
        }
        // What else reaches out of the process, and the page never does: namespaces, userfaults, keys, the shared
        // memory, semaphores and queues of the system, secret memory, the watching of files.
        for call in [
            libc::SYS_unshare,
            libc::SYS_setns,
            libc::SYS_userfaultfd,
            libc::SYS_keyctl,
            libc::SYS_add_key,
            libc::SYS_request_key,
            libc::SYS_shmget,
            libc::SYS_shmat,
            libc::SYS_shmctl,
            libc::SYS_semget,
            libc::SYS_semop,
            libc::SYS_semtimedop,
            libc::SYS_semctl,
            libc::SYS_msgget,
            libc::SYS_msgsnd,
            libc::SYS_msgrcv,
            libc::SYS_msgctl,
            libc::SYS_mq_open,
            libc::SYS_memfd_secret,
            libc::SYS_inotify_init1,
            libc::SYS_inotify_add_watch,
            libc::SYS_fanotify_init,
            // file_setattr: not in every libc crate.
            469,
            // process_madvise and process_mrelease: the memory of another process.
            440,
            448,
        ] {
            rules.insert(call, Vec::new());
        }
        #[cfg(target_arch = "x86_64")]
        rules.insert(libc::SYS_inotify_init, Vec::new());
        // Calls that only name others, or that the page never needs even for itself.
        for call in [libc::SYS_ioprio_set, libc::SYS_move_pages, libc::SYS_migrate_pages] {
            rules.insert(call, Vec::new());
        }
        // clone3 hides its flags behind a pointer. ENOSYS makes the C library use clone.
        let mut missing = BTreeMap::from([(libc::SYS_clone3, Vec::new())]);
        #[cfg(target_arch = "x86_64")]
        {
            add_x32(&mut missing, &[]);
            // The calls that x32 has numbers of its own for: execve, ptrace, rt_sigqueueinfo, rt_tgsigqueueinfo,
            // process_vm_readv, process_vm_writev, execveat and move_pages; and ioctl, which is refused whole there.
            add_x32(&mut rules, &[514, 520, 521, 524, 533, 536, 539, 540, 545]);
        }
        apply(missing, libc::ENOSYS)?;
        apply(rules, libc::EPERM)
    }

    // x32 is a second way into the kernel of x86_64 that the filter sees as the same machine: its numbers have a bit
    // of their own. Each rule counts for them too, and its own numbers are refused whole.
    #[cfg(target_arch = "x86_64")]
    fn add_x32(rules: &mut BTreeMap<i64, Vec<SeccompRule>>, own: &[i64]) {
        const X32: i64 = 0x4000_0000;
        let same: Vec<_> = rules
            .iter()
            .map(|(call, of_call)| (call | X32, of_call.clone()))
            .collect();
        rules.extend(same);
        rules.extend(own.iter().map(|call| (call | X32, Vec::new())));
    }

    // From now on the calls of the rules answer with the error.
    fn apply(rules: BTreeMap<i64, Vec<SeccompRule>>, error: i32) -> Result<(), Box<dyn std::error::Error>> {
        let answer = SeccompAction::Errno(error.unsigned_abs());
        let arch = std::env::consts::ARCH.try_into()?;
        let filter = SeccompFilter::new(rules, SeccompAction::Allow, answer, arch)?;
        let program: BpfProgram = filter.try_into()?;
        seccompiler::apply_filter(&program)?;
        Ok(())
    }
}

// A path in the profile of macOS.
#[cfg(any(test, target_os = "macos"))]
fn quoted(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
}

// The same, as it really is: the sandbox compares those.
#[cfg(any(test, target_os = "macos"))]
fn real(path: &str) -> String {
    quoted(&realish(path, PLATFORM).unwrap_or_else(|| path.to_owned()))
}

// Every step of a path: as written, and each folder and link that the kernel walks over to reach it.
#[cfg(any(test, target_os = "macos"))]
fn steps(path: &str, into: &mut std::collections::BTreeSet<String>) {
    let mut written = path;
    while !written.is_empty() {
        into.insert(written.to_owned());
        written = written.rsplit_once('/').map_or("", |(up, _)| up);
    }
    into.insert("/".to_owned());
    // The parts that are left, the next one last.
    let parts = |path: &str| -> Vec<String> {
        path.split('/')
            .rev()
            .filter(|part| !matches!(*part, "" | "."))
            .map(str::to_owned)
            .collect()
    };
    let mut left = parts(path);
    let mut at = String::new();
    // As many links as a system follows at most.
    let mut links = 40;
    while let Some(part) = left.pop() {
        if part == ".." {
            at.truncate(at.rfind('/').unwrap_or(0));
            continue;
        }
        let next = format!("{at}/{part}");
        into.insert(next.clone());
        match std::fs::read_link(&next) {
            Ok(to) if links > 0 => {
                links -= 1;
                let to = to.to_string_lossy();
                if to.starts_with('/') {
                    at.clear();
                }
                left.extend(parts(&to));
            }
            _ => at = next,
        }
    }
}

// The profile of the sandbox of macOS for a wish.
#[cfg(any(test, target_os = "macos"))]
fn profile(wish: &Wish, port: u16) -> String {
    let mut profile = String::from("(version 1)\n(deny default)\n(allow signal (target self))\n");
    // To reach a file the kernel looks at each step to it: that it is there, never what a folder holds.
    let mut walked = std::collections::BTreeSet::new();
    for path in wish.folders.iter().chain(&wish.files).chain(&wish.sockets) {
        steps(path, &mut walked);
    }
    let walked: String = walked
        .iter()
        .map(|path| format!(" (literal {})", quoted(path)))
        .collect();
    profile += &format!("(allow file-read-metadata{walked})\n");
    for folder in &wish.folders {
        profile += &format!("(allow file-read* (subpath {}))\n", real(folder));
    }
    for file in &wish.files {
        profile += &format!("(allow file-read* (literal {}))\n", real(file));
        // Also under its own name, for a link that is replaced by a file.
        let folder = path::dirname(file);
        let folder = realish(&folder, PLATFORM).unwrap_or(folder);
        let own = path::join(&[&folder, &path::basename(file, None)]);
        profile += &format!("(allow file-read* (literal {}))\n", quoted(&own));
    }
    for folder in &wish.sockets {
        profile += &format!(
            "(allow network-outbound (remote unix-socket (subpath {})))\n",
            real(folder)
        );
    }
    profile + &format!("(allow network-inbound (local tcp \"localhost:{port}\"))\n")
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{CStr, CString, c_char, c_int};

    use super::{Wish, profile};

    // Apple marks both as deprecated since macOS 10.8 (sandbox.h). They are in libSystem.
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(error: *mut c_char);
    }

    pub(super) fn lock(wish: &Wish, port: u16) -> Result<(), String> {
        let profile = CString::new(profile(wish, port)).map_err(|_| "sandbox: a path with a byte 0")?;
        let mut error = std::ptr::null_mut();
        // SAFETY: both pointers live through the call.
        if unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut error) } == 0 {
            return Ok(());
        }
        if error.is_null() {
            return Err("sandbox_init: no reason".into());
        }
        // SAFETY: the text is a C string until it is freed, and it is freed once, as the header says.
        let said = unsafe {
            let said = CStr::from_ptr(error).to_string_lossy().into_owned();
            sandbox_free_error(error);
            said
        };
        Err(format!("sandbox_init: {said}"))
    }
}

// The counter of the heap: the allocator of the system, which says no above the limit. It counts in every process of
// ksproxy and limits only the page.
struct Counted;

static HELD: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(usize::MAX);

#[global_allocator]
static ALLOCATOR: Counted = Counted;

// Whether `more` bytes may be held; they are counted then.
fn take(more: usize) -> bool {
    let held = HELD.fetch_add(more, Ordering::Relaxed).saturating_add(more);
    let fits = held <= MOST.load(Ordering::Relaxed);
    if !fits {
        HELD.fetch_sub(more, Ordering::Relaxed);
    }
    fits
}

fn give(back: usize) {
    HELD.fetch_sub(back, Ordering::Relaxed);
}

// SAFETY: every call goes to the allocator of the system with the arguments it came with; a null answer is one that
// GlobalAlloc allows.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !take(layout.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: the layout is that of the caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !take(layout.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: the layout is that of the caller.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let more = size.saturating_sub(layout.size());
        if !take(more) {
            return std::ptr::null_mut();
        }
        // SAFETY: the block and the sizes are those of the caller.
        let moved = unsafe { System.realloc(at, layout, size) };
        if moved.is_null() {
            give(more);
        } else {
            give(layout.size().saturating_sub(size));
        }
        moved
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        give(layout.size());
        // SAFETY: the block and its layout are those of the caller.
        unsafe { System.dealloc(at, layout) }
    }
}

/// The limit that is set.
#[cfg(test)]
pub(crate) fn most_heap() -> usize {
    MOST.load(Ordering::Relaxed)
}

/// The most bytes that the heap of this process may hold from here on: more ends it, as --max-old-space-size of Node.
pub(crate) fn limit_heap(bytes: usize) {
    MOST.store(bytes, Ordering::Relaxed);
}

#[cfg(test)]
#[path = "lock_tests.rs"]
pub(crate) mod tests;
