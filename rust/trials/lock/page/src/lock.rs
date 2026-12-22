//! The lock: what the page may do is named, the rest is refused by the system, for the whole process and for good.
use std::path::PathBuf;

pub struct Wish {
    /// Folders that may be read, with all in them.
    pub folders: Vec<PathBuf>,
    /// Single files that may be read.
    pub files: Vec<PathBuf>,
    /// The folders of the control sockets, the only ones to connect to where the system can tell them apart.
    pub sockets: Vec<PathBuf>,
    /// The port that the page listens on already.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub port: u16,
}

pub fn lock(wish: &Wish) -> Result<String, String> {
    // Only for the trial: shows that each try works without the lock.
    if std::env::var_os("TRIAL_NO_LOCK").is_some() {
        return Ok("no lock".to_owned());
    }
    #[cfg(target_os = "linux")]
    return linux::lock(wish);
    #[cfg(target_os = "macos")]
    return macos::lock(wish);
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Wish;
    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, LandlockStatus, PathBeneath, PathFd, Ruleset, RulesetAttr,
        RulesetCreatedAttr, Scope,
    };
    use seccompiler::{
        BpfProgram, SeccompAction,
        SeccompCmpArgLen::{Dword, Qword},
        SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };
    use std::collections::BTreeMap;

    /// Only for the trial: TRIAL_ABI=1 locks as a kernel of that Landlock version would; TRIAL_NO_SECCOMP leaves the second part out.
    fn abi() -> ABI {
        match std::env::var("TRIAL_ABI").ok().and_then(|v| v.parse::<i32>().ok()) {
            Some(1) => ABI::V1,
            Some(3) => ABI::V3,
            Some(4) => ABI::V4,
            _ => ABI::V9,
        }
    }

    pub fn lock(wish: &Wish) -> Result<String, String> {
        if std::env::var_os("TRIAL_OLD_KERNEL").is_some() {
            // landlock_create_ruleset, on every machine; the libc crate has no name for it on musl.
            missing(444).map_err(|e| e.to_string())?;
        }
        let said = files(wish)?;
        if std::env::var_os("TRIAL_NO_SECCOMP").is_some() {
            return Ok(said);
        }
        calls().map_err(|e| format!("seccomp: {e}"))?;
        Ok(format!("{said}, seccomp"))
    }

    /// Landlock. What the kernel does not know is left out, but the files (kernel 5.13) must work.
    fn files(wish: &Wish) -> Result<String, String> {
        let abi = abi();
        let text = |e: &dyn std::fmt::Display| format!("landlock: {e}");
        let mut rules = Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::from_all(ABI::V1))
            .map_err(|e| text(&e))?
            .set_compatibility(CompatLevel::BestEffort)
            .handle_access(AccessFs::from_all(abi))
            .map_err(|e| text(&e))?;
        if !AccessNet::from_all(abi).is_empty() {
            rules = rules.handle_access(AccessNet::from_all(abi)).map_err(|e| text(&e))?;
        }
        if !Scope::from_all(abi).is_empty() {
            rules = rules.scope(Scope::from_all(abi)).map_err(|e| text(&e))?;
        }
        let mut rules = rules.create().map_err(|e| text(&e))?;
        for path in &wish.folders {
            // A folder that is not there yet cannot be named.
            let Ok(fd) = PathFd::new(path) else { continue };
            rules = rules
                .add_rule(PathBeneath::new(fd, AccessFs::ReadFile | AccessFs::ReadDir))
                .map_err(|e| text(&e))?;
        }
        // Since kernel 7.1 Landlock also names the sockets that may be asked. An older kernel leaves this rule out.
        if abi as i32 >= ABI::V9 as i32 {
            for path in &wish.sockets {
                let Ok(fd) = PathFd::new(path) else { continue };
                rules = rules
                    .add_rule(PathBeneath::new(fd, AccessFs::ResolveUnix))
                    .map_err(|e| text(&e))?;
            }
        }
        for path in &wish.files {
            let Ok(fd) = PathFd::new(path) else { continue };
            rules = rules
                .add_rule(PathBeneath::new(fd, AccessFs::ReadFile))
                .map_err(|e| text(&e))?;
        }
        let status = rules.restrict_self().map_err(|e| text(&e))?;
        match status.landlock {
            LandlockStatus::Available { effective_abi, .. } => {
                Ok(format!("landlock kernel ABI {}, asked {}", effective_abi as i32, abi as i32))
            }
            other => Err(format!("landlock: {other:?}")),
        }
    }

    /// seccomp: the system calls that the page never needs answer EPERM.
    fn calls() -> Result<(), Box<dyn std::error::Error>> {
        let is = |arg, len, op, value| SeccompCondition::new(arg, len, op, value);
        let one = |c| SeccompRule::new(vec![c]);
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
            // fchmodat2, setxattrat, removexattrat: not in every libc crate
            452,
            463,
            466,
        ];
        for call in whole {
            rules.insert(call, vec![]);
        }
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
            rules.insert(call, vec![]);
        }
        // Opened for reading only.
        for bits in [libc::O_WRONLY, libc::O_RDWR, libc::O_CREAT, libc::O_TRUNC] {
            let bits = bits as u64;
            rules
                .entry(libc::SYS_openat)
                .or_default()
                .push(one(is(2, Dword, SeccompCmpOp::MaskedEq(bits), bits)?)?);
            #[cfg(target_arch = "x86_64")]
            rules
                .entry(libc::SYS_open)
                .or_default()
                .push(one(is(1, Dword, SeccompCmpOp::MaskedEq(bits), bits)?)?);
        }
        // Threads, but no process.
        rules.insert(
            libc::SYS_clone,
            vec![one(is(0, Qword, SeccompCmpOp::MaskedEq(libc::CLONE_THREAD as u64), 0)?)?],
        );
        // Sockets of this machine's files only: the control socket of another start is asked whether it lives.
        for call in [libc::SYS_socket, libc::SYS_socketpair] {
            rules.insert(call, vec![one(is(0, Dword, SeccompCmpOp::Ne, libc::AF_UNIX as u64)?)?]);
        }
        // Signal 0 asks whether a process lives; every other one is refused.
        rules.insert(libc::SYS_kill, vec![one(is(1, Dword, SeccompCmpOp::Ne, 0)?)?]);
        let arch = std::env::consts::ARCH.try_into()?;
        let filter = SeccompFilter::new(rules, SeccompAction::Allow, SeccompAction::Errno(libc::EPERM as u32), arch)?;
        // clone3 hides its flags behind a pointer. ENOSYS makes the C library use clone.
        missing(libc::SYS_clone3)?;
        let program: BpfProgram = filter.try_into()?;
        seccompiler::apply_filter(&program)?;
        Ok(())
    }

    /// From now on this system call answers ENOSYS, as on a kernel that does not have it.
    fn missing(call: i64) -> Result<(), Box<dyn std::error::Error>> {
        let rules = BTreeMap::from([(call, vec![])]);
        let enosys = SeccompAction::Errno(libc::ENOSYS as u32);
        let filter = SeccompFilter::new(rules, SeccompAction::Allow, enosys, std::env::consts::ARCH.try_into()?)?;
        let program: BpfProgram = filter.try_into()?;
        seccompiler::apply_filter(&program)?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::Wish;
    use std::ffi::{CStr, CString, c_char, c_int};
    use std::path::{Path, PathBuf};

    // Apple marks both as deprecated since macOS 10.8 (sandbox.h). They are in libSystem.
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(error: *mut c_char);
    }

    /// The real path, since the sandbox compares those: the part that exists is resolved, the rest is added.
    fn real(path: &Path) -> PathBuf {
        match (path.canonicalize(), path.parent(), path.file_name()) {
            (Ok(found), _, _) => found,
            (_, Some(parent), Some(name)) => real(parent).join(name),
            _ => path.to_owned(),
        }
    }

    fn text(path: &Path) -> Result<String, String> {
        quoted(&real(path))
    }

    fn quoted(path: &Path) -> Result<String, String> {
        let path = path.to_str().ok_or("sandbox: a path that is not UTF-8")?;
        Ok(format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")))
    }

    pub fn lock(wish: &Wish) -> Result<String, String> {
        let mut profile = String::from("(version 1)\n(deny default)\n(allow signal (target self))\n");
        for path in &wish.folders {
            profile += &format!("(allow file-read* (subpath {}))\n", text(path)?);
        }
        for path in &wish.files {
            profile += &format!("(allow file-read* (literal {}))\n", text(path)?);
            // Also under its own name, for a link that is replaced by a file.
            if let (Some(folder), Some(name)) = (path.parent(), path.file_name()) {
                let own = quoted(&real(folder).join(name))?;
                profile += &format!("(allow file-read* (literal {own}))\n");
            }
        }
        for path in &wish.sockets {
            profile += &format!("(allow network-outbound (remote unix-socket (subpath {})))\n", text(path)?);
        }
        if std::env::var_os("TRIAL_NO_INBOUND").is_none() {
            profile += &format!("(allow network-inbound (local tcp \"localhost:{}\"))\n", wish.port);
        }
        let profile = CString::new(profile).map_err(|e| e.to_string())?;
        let mut error = std::ptr::null_mut();
        // SAFETY: both pointers live through the call; the error text is copied, then freed as the header says.
        unsafe {
            if sandbox_init(profile.as_ptr(), 0, &mut error) == 0 {
                return Ok("sandbox_init".to_owned());
            }
            let said = if error.is_null() {
                "no reason".to_owned()
            } else {
                CStr::from_ptr(error).to_string_lossy().into_owned()
            };
            if !error.is_null() {
                sandbox_free_error(error);
            }
            Err(format!("sandbox_init: {said}"))
        }
    }
}
