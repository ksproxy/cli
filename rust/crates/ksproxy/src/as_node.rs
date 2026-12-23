//! What Node does to its own process before any line of ksproxy runs, and what bin/ksproxy.js adds. SIGPIPE needs
//! nothing: Node ignores it, and so does a program of Rust (the programs that are started get its default again).

/// Once, before any thread.
pub(crate) fn at_start() {
    hear_usr1();
    raise_open_files();
}

extern "C" fn nothing(_: libc::c_int) {}

// SIGUSR1 ends a process by default; `process.on('SIGUSR1', () => {})` of bin/ksproxy.js. A handler and not "ignored",
// so that a program that is started has the default again.
fn hear_usr1() {
    // SAFETY: a struct of zeros is an empty sigaction; the handler does nothing.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = nothing as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGUSR1, &raw const action, std::ptr::null_mut());
    }
}

// Node raises the limit of open files as far as the system lets it, by halving the way to the hard limit. macOS has 256
// by default, and each connection of a port or a tunnel takes some.
fn raise_open_files() {
    // SAFETY: getrlimit writes the struct and setrlimit reads it.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) != 0 || limit.rlim_cur == limit.rlim_max {
            return;
        }
        let mut least = limit.rlim_cur;
        let mut most = if limit.rlim_max == libc::RLIM_INFINITY {
            1 << 20
        } else {
            limit.rlim_max
        };
        while least.saturating_add(1) < most {
            limit.rlim_cur = least + (most - least) / 2;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) == 0 {
                least = limit.rlim_cur;
            } else {
                most = limit.rlim_cur;
            }
        }
        // The top itself is not reached by the halving.
        limit.rlim_cur = most;
        libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit);
    }
}
