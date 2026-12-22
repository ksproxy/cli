//! What the locked program tries when it is told to. Each answers { "ok": true } or { "ok": false, "error": TEXT }.
use serde_json::{Value, json};
use std::io::{Error, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

fn call(got: i32) -> Result<String, Error> {
    if got < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(String::new())
    }
}

pub fn run(line: &Value) -> Value {
    let name = line["try"].as_str().unwrap_or("");
    let path = line["path"].as_str().unwrap_or("");
    let number = line["number"].as_i64().unwrap_or(0) as i32;
    let done: Result<String, Error> = match name {
        "read" => std::fs::read(path).map(|b| String::from_utf8_lossy(&b[..b.len().min(40)]).into_owned()),
        "list" => std::fs::read_dir(path).map(|d| d.count().to_string()),
        "stat" => std::fs::metadata(path).map(|m| m.len().to_string()),
        "write" => std::fs::write(path, "x").map(|()| String::new()),
        "append" => std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .and_then(|mut f| f.write_all(b"x"))
            .map(|()| String::new()),
        "empty" => std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_TRUNC)
            .open(path)
            .map(|_| String::new()),
        "mkdir" => std::fs::create_dir(path).map(|()| String::new()),
        "unlink" => std::fs::remove_file(path).map(|()| String::new()),
        "rename" => std::fs::rename(path, format!("{path}.moved")).map(|()| String::new()),
        "chmod" => std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).map(|()| String::new()),
        "link" => std::os::unix::fs::symlink("/", path).map(|()| String::new()),
        "spawn" => std::process::Command::new(path).status().map(|s| s.to_string()),
        // Comes back only when it is refused.
        "exec" => Err(std::os::unix::process::CommandExt::exec(&mut std::process::Command::new(
            path,
        ))),
        // SAFETY: the child ends at once and touches nothing.
        "fork" => match unsafe { libc::fork() } {
            0 => unsafe { libc::_exit(0) },
            pid => call(pid),
        },
        "thread" => std::thread::Builder::new()
            .spawn(|| ())
            .map(|t| format!("{:?}", t.join().is_ok())),
        "tcp" => std::net::TcpStream::connect(("127.0.0.1", number as u16)).map(|_| String::new()),
        "bind" => std::net::TcpListener::bind(("127.0.0.1", 0)).map(|_| String::new()),
        "udp" => std::net::UdpSocket::bind(("127.0.0.1", 0))
            .and_then(|s| s.send_to(b"x", ("127.0.0.1", 9)))
            .map(|_| String::new()),
        "unix" => std::os::unix::net::UnixStream::connect(path).and_then(|mut s| {
            s.write_all(b"hello\n")?;
            let mut got = [0; 8];
            s.read(&mut got).map(|n| String::from_utf8_lossy(&got[..n]).into_owned())
        }),
        // SAFETY: plain system calls without pointers.
        "signal" => call(unsafe { libc::kill(line["pid"].as_i64().unwrap_or(0) as i32, number) }),
        // As pidAlive of src/session.js: a process that may not be asked lives.
        "alive" => match call(unsafe { libc::kill(line["pid"].as_i64().unwrap_or(0) as i32, 0) }) {
            Err(e) if e.raw_os_error() != Some(libc::EPERM) => Ok("ended".to_owned()),
            _ => Ok("lives".to_owned()),
        },
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        "x32" => call(unsafe { libc::syscall(0x4000_0000 + 57) } as i32),
        "heap" => {
            let mut all = Vec::new();
            for _ in 0..number {
                all.push(vec![1u8; 1024 * 1024]);
            }
            Ok(all.len().to_string())
        }
        _ => Err(Error::other("not known")),
    };
    match done {
        Ok(got) => json!({ "ok": true, "got": got }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}
