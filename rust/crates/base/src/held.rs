//! Who holds a pipe of a run that did not end, said by the run itself in a test run on a Mac, without another program
//! to get in the way. Process numbers, program names and descriptor numbers alone: an argument, a path or what a pipe
//! carries can be a secret. Not in a build for users.
#![cfg(all(target_os = "macos", debug_assertions))]
#![allow(unsafe_code)]

use std::fmt::Write;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

// <sys/proc_info.h>, what the package `libc` does not have.
const PROC_PIDFDPIPEINFO: libc::c_int = 6;
const PROC_ALL_PIDS: u32 = 1;

#[repr(C)]
struct FileInfo {
    open_flags: u32,
    status: u32,
    offset: i64,
    kind: i32,
    guard_flags: u32,
}

#[repr(C)]
struct PipeInfo {
    stat: libc::vinfo_stat,
    handle: u64,
    peer: u64,
    status: libc::c_int,
    reserved: libc::c_int,
}

#[repr(C)]
struct PipeFdInfo {
    file: FileInfo,
    pipe: PipeInfo,
}

// As the system header has it; the call says it wrote less when the two differ.
const _: () = assert!(size_of::<PipeFdInfo>() == 184);

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn pipe_of(pid: i32, fd: RawFd) -> Result<PipeFdInfo, i32> {
    // SAFETY: the struct is numbers alone, for which every byte 0 is a value.
    let mut info: PipeFdInfo = unsafe { std::mem::zeroed() };
    let size = size_of::<PipeFdInfo>() as libc::c_int;
    // SAFETY: the system writes at most `size` bytes into the struct that the pointer names.
    let written = unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDPIPEINFO, (&raw mut info).cast(), size) };
    if written == size { Ok(info) } else { Err(errno()) }
}

// The descriptors of the pipes of a process; an error number when they cannot be read.
fn pipes_of(pid: i32) -> Result<Vec<RawFd>, i32> {
    // SAFETY: a proc_fdinfo is two numbers, for which every byte 0 is a value.
    let mut list: Vec<libc::proc_fdinfo> = vec![unsafe { std::mem::zeroed() }; 4096];
    let size = (list.len() * size_of::<libc::proc_fdinfo>()) as libc::c_int;
    // SAFETY: the system writes at most `size` bytes into the list.
    let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, list.as_mut_ptr().cast(), size) };
    if written <= 0 {
        return Err(errno());
    }
    let count = usize::try_from(written).unwrap_or(0) / size_of::<libc::proc_fdinfo>();
    Ok(list
        .iter()
        .take(count)
        .filter(|open| open.proc_fdtype == libc::PROX_FDTYPE_PIPE as u32)
        .map(|open| open.proc_fd)
        .collect())
}

fn name_of(pid: i32) -> String {
    let mut name = [0u8; 64];
    // SAFETY: the system writes at most the length of the buffer into it.
    let length = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    let length = usize::try_from(length).unwrap_or(0);
    String::from_utf8_lossy(name.get(..length).unwrap_or_default()).into_owned()
}

fn all_pids() -> Vec<i32> {
    let mut pids = vec![0i32; 16384];
    let size = (pids.len() * size_of::<i32>()) as libc::c_int;
    // SAFETY: the system writes at most `size` bytes into the list.
    let written = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, pids.as_mut_ptr().cast(), size) };
    pids.truncate(usize::try_from(written).unwrap_or(0) / size_of::<i32>());
    pids.retain(|&pid| pid > 0);
    pids
}

/// What the system says of the pipe at `fd` of this process at this moment. With `read`, one read that does not wait is
/// made at the end, which takes what is there.
pub(crate) fn look(fd: RawFd, read: bool) -> String {
    let began = Instant::now();
    let mut said = String::new();
    let mut asked = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll reads and writes the one entry, and with a time of 0 it returns at once.
    let polled = unsafe { libc::poll(&raw mut asked, 1, 0) };
    let poll_error = if polled < 0 { errno() } else { 0 };
    let mut waiting: libc::c_int = 0;
    // SAFETY: FIONREAD writes one int.
    let counted = unsafe { libc::ioctl(fd, libc::FIONREAD, &raw mut waiting) };
    let count_error = if counted < 0 { errno() } else { 0 };
    write!(
        said,
        "poll {polled} revents {:#x} errno {poll_error}, FIONREAD {counted} of {waiting} bytes errno {count_error}, \
         SPAWNING held {}",
        asked.revents,
        crate::started::spawning()
    )
    .ok();
    let own = i32::try_from(std::process::id()).unwrap_or(0);
    match pipe_of(own, fd) {
        Err(error) => {
            write!(said, ", descriptor {fd} is no pipe that can be read: errno {error}").ok();
        }
        Ok(info) => {
            let peer = info.pipe.peer;
            write!(
                said,
                ", descriptor {fd}: handle {:#x} peer {peer:#x} status {:#x}",
                info.pipe.handle, info.pipe.status
            )
            .ok();
            let (mut holders, mut unread) = (Vec::new(), 0);
            for pid in all_pids() {
                let Ok(pipes) = pipes_of(pid) else {
                    unread += 1;
                    continue;
                };
                for open in pipes {
                    if peer != 0 && pipe_of(pid, open).is_ok_and(|one| one.pipe.handle == peer) {
                        let who = if pid == own {
                            "this process".to_owned()
                        } else {
                            name_of(pid)
                        };
                        holders.push(format!("{pid} {who} descriptor {open}"));
                    }
                }
            }
            write!(
                said,
                ", the other side is held by {holders:?}, {unread} processes not readable"
            )
            .ok();
        }
    }
    if read {
        let mut byte = [0u8; 64];
        // SAFETY: read writes at most the length of the buffer into it; the descriptor does not block (tokio set it).
        let got = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), byte.len()) };
        let error = if got < 0 { errno() } else { 0 };
        write!(said, ", a read gives {got} errno {error}").ok();
    }
    write!(said, " (the look took {:?})", began.elapsed()).ok();
    said
}

/// The looks at the cut and after it, on standard error. `at_exit` is the look made when the end of the program was
/// noticed, where its pipe had nothing to read then.
pub(crate) fn say(
    fd: RawFd,
    name: &str,
    child: Option<i32>,
    looks: u32,
    started: Instant,
    reaped: Option<Instant>,
    at_exit: Option<&str>,
) {
    let cut = Instant::now();
    let lived = cut.duration_since(started);
    let noticed = reaped.map(|at| at.duration_since(started));
    let mut said = format!(
        "{name} of the program {child:?} did not end: cut {lived:?} after its start, its exit noticed {noticed:?} after \
         its start, descriptor {fd}, {looks} looks"
    );
    write!(
        said,
        "\n  at the exit: {}",
        at_exit.unwrap_or("there was something to read")
    )
    .ok();
    for after in [0, 20, 50, 100, 300] {
        std::thread::sleep(Duration::from_millis(after).saturating_sub(cut.elapsed()));
        write!(said, "\n  {after} ms after the cut: {}", look(fd, after == 300)).ok();
    }
    write!(
        said,
        "\n  since the start of the program: {:?}",
        crate::started::spawns_since(started)
    )
    .ok();
    eprintln!("{said}");
}
