//! src/trust.js: reading a file of ksproxy's own with a limit (`readLimitedFile`), and the extra CA certificates of the
//! inventory.

mod certificates;

pub(crate) use certificates::extra_cas;
pub use certificates::{
    BUNDLE_FILE, CaFile, Certificate, TrustError, Trusted, apply_extra_cas, bundle_text, has_expired, read_ca_text,
    read_extra_cas, remove_bundle, trust_lines, write_bundle,
};

use crate::js::system_error;
use crate::text::size_text;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};

/// The most bytes that is read from a file of ksproxy's own: the inventory, the inventory of another project, the TLS
/// files of expose and the extra CA files.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Why a file is not read, as a refusal says it after the file's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProblem(pub String);

/// Why `read_limited_file` gave no bytes.
#[derive(Debug)]
pub enum ReadError {
    /// The file is not one that is read (`FileProblem` of the JavaScript).
    File(FileProblem),
    /// Any other failure, such as a missing file, with the name of the system call.
    System(io::Error, &'static str),
}

impl ReadError {
    /// The message of the error that the JavaScript throws for `file`.
    pub fn message(&self, file: &str) -> String {
        match self {
            ReadError::File(problem) => problem.0.clone(),
            // Node names the file for the calls that take its path.
            ReadError::System(error, call @ ("open" | "stat")) => system_error(error, call, &[file]),
            ReadError::System(error, call) => system_error(error, call, &[]),
        }
    }
}

/// The bytes of a file. Only a regular file is read; with `pipes`, also the pipe of a process substitution
/// (/dev/fd/N, /proc/self/fd/N). A named pipe that nothing writes never blocks. The read stops one byte past
/// `max_bytes`, whatever size the file says it has.
pub fn read_limited_file(file: &str, pipes: bool, max_bytes: u64) -> Result<Vec<u8>, ReadError> {
    let failed = |call| move |error| ReadError::System(error, call);
    let substitution = ["/dev/fd/", "/proc/self/fd/"].iter().any(|start| {
        let number = file.strip_prefix(start);
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    });
    let pipe = pipes && substitution && std::fs::metadata(file).map_err(failed("stat"))?.file_type().is_fifo();
    // Without waiting: opening a named pipe that nothing writes would block, and Ctrl-C could not end it.
    let wait = if pipe { 0 } else { libc::O_NONBLOCK };
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(wait)
        .open(file)
        .map_err(failed("open"))?;
    let kind = opened.metadata().map_err(failed("fstat"))?.file_type();
    let refused = |text: String| Err(ReadError::File(FileProblem(text)));
    if !kind.is_file() && !(pipe && kind.is_fifo()) {
        return refused("is not a regular file".to_owned());
    }
    let mut bytes = Vec::new();
    let most = max_bytes.saturating_add(1);
    opened.take(most).read_to_end(&mut bytes).map_err(failed("read"))?;
    if bytes.len() as u64 > max_bytes {
        return refused(format!("is larger than {}", size_text(max_bytes)));
    }
    Ok(bytes)
}

// test/trust.test.js: readLimitedFile
#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use std::io::Write;
    use std::os::fd::AsRawFd;

    fn read(file: &str, pipes: bool, max: u64) -> Result<String, String> {
        read_limited_file(file, pipes, max)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .map_err(|error| error.message(file))
    }

    #[test]
    fn only_a_regular_file_is_read_and_only_up_to_the_limit() {
        let dir = std::env::temp_dir().join(format!("ksp-trust-{}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.to_str().unwrap();
        let plain = format!("{dir}/plain");
        std::fs::write(&plain, "first \u{e9} text\n").unwrap();
        assert_eq!(read(&plain, false, MAX_FILE_BYTES), Ok("first \u{e9} text\n".into()));
        assert_eq!(read(&plain, false, 14), Ok("first \u{e9} text\n".into()));
        assert_eq!(read(&plain, false, 13), Err("is larger than 13 B".into()));
        let missing = format!("{dir}/none");
        assert_eq!(
            read(&missing, false, 9),
            Err(format!("ENOENT: no such file or directory, open '{missing}'"))
        );
        assert!(matches!(
            read_limited_file(&missing, true, 9),
            Err(ReadError::System(..))
        ));
        let fifo = format!("{dir}/pipe");
        let name = std::ffi::CString::new(fifo.clone()).unwrap();
        // SAFETY: the name is a text that ends in one byte 0.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        for file in [fifo.as_str(), dir, "/dev/zero"] {
            for pipes in [true, false] {
                assert_eq!(read(file, pipes, 9), Err("is not a regular file".into()), "{file}");
            }
        }
        assert_eq!(
            read("/dev/zero", false, MAX_FILE_BYTES),
            Err("is not a regular file".into())
        );
    }

    #[test]
    fn a_pipe_of_a_process_substitution_is_read_when_pipes_are_allowed() {
        for name in ["/dev/fd", "/proc/self/fd"] {
            let (from, mut to) = io::pipe().unwrap();
            to.write_all(b"second text").unwrap();
            drop(to);
            let file = format!("{name}/{}", from.as_raw_fd());
            if !std::path::Path::new(&file).exists() {
                continue;
            }
            assert_eq!(read(&file, false, 99), Err("is not a regular file".into()), "{file}");
            assert_eq!(read(&file, true, 99), Ok("second text".into()), "{file}");
        }
        let (from, mut to) = io::pipe().unwrap();
        to.write_all(&[0; 100]).unwrap();
        drop(to);
        let file = format!("/dev/fd/{}", from.as_raw_fd());
        assert_eq!(read(&file, true, 99), Err("is larger than 99 B".into()));
    }

    // test/trust.test.js: the read stops one byte past the limit whatever size the file says it has, and the file is
    // closed. A file of /proc is a regular file that says it is empty.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_read_stops_past_the_limit_whatever_size_the_file_says_and_the_file_is_closed() {
        assert_eq!(std::fs::metadata("/proc/self/maps").unwrap().len(), 0);
        assert_eq!(read("/proc/self/maps", false, 10), Err("is larger than 10 B".into()));
        let file = std::env::temp_dir().join(format!("ksp-trust-closed-{}", tmp_names::tag()));
        std::fs::write(&file, "0123456789ab").unwrap();
        let file = std::fs::canonicalize(file).unwrap();
        let open = || {
            let all = std::fs::read_dir("/proc/self/fd").unwrap().flatten();
            all.filter_map(|fd| std::fs::read_link(fd.path()).ok())
                .filter(|target| *target == file)
                .count()
        };
        for max in [99, 5] {
            read(file.to_str().unwrap(), false, max).ok();
            assert_eq!(open(), 0, "{max}");
        }
        std::fs::remove_file(&file).ok();
    }

    // test/trust.test.js: a pipe of a process substitution is opened with waiting: what its writer writes later is read.
    #[test]
    fn a_pipe_of_a_process_substitution_is_waited_for() {
        let (from, mut to) = io::pipe().unwrap();
        let file = format!("/dev/fd/{}", from.as_raw_fd());
        if !std::path::Path::new(&file).exists() {
            return;
        }
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            to.write_all(b"written later").unwrap();
        });
        assert_eq!(read(&file, true, 99), Ok("written later".into()));
        writer.join().unwrap();
    }
}
