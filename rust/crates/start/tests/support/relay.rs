//! The stand-in ssh in stream mode becomes this test program, which does what `ssh -W` does: its standard input to the
//! port of the service, what comes back to its output.

#![allow(dead_code)]

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::fd::FromRawFd;

/// The script of a stream: the program writes its own lines to its output, so that of the relay goes to another
/// descriptor.
pub const SCRIPT: &str = "exec 3>&1 >/dev/null; exec \"$KSPROXY_FAKE_PROGRAM\" --exact relay_process --nocapture";

/// The body of the test `relay_process`; nothing in a run of the tests.
pub fn relay() {
    let Some(port) = std::env::var("KSPROXY_FAKE_PORT")
        .ok()
        .and_then(|port| port.parse::<u16>().ok())
    else {
        return;
    };
    let mut service = TcpStream::connect(("127.0.0.1", port)).expect("the service");
    let mut to = service.try_clone().expect("the service");
    let writer = std::thread::spawn(move || {
        // SAFETY: the standard input of this process, which nothing else of it reads.
        let mut input = unsafe { File::from_raw_fd(0) };
        pass(&mut input, &mut to);
        to.shutdown(Shutdown::Write).ok();
    });
    // SAFETY: the shell that became this process opened it, and nothing else of it uses it.
    let mut output = unsafe { File::from_raw_fd(3) };
    pass(&mut service, &mut output);
    drop(output);
    writer.join().expect("the input");
    ksp_base::started::exit(0);
}

// Not `io::copy`: its splice holds the lock of the pipe while the socket is full.
fn pass(from: &mut impl Read, to: &mut impl Write) {
    let mut chunk = [0_u8; 65536];
    while let Ok(size @ 1..) = from.read(&mut chunk) {
        if to.write_all(&chunk[..size]).is_err() {
            return;
        }
    }
}
