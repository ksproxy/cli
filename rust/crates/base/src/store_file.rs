//! `readFileOfStore` of src/vault.js: how ksproxy reads a file of the secret store, which other parts read too.

use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;

/// The most bytes of a file of the store.
pub const MAX_STORE_FILE_BYTES: usize = 1024 * 1024;
/// The texts of the `VaultError` of a file that cannot be used.
pub const UNREADABLE: &str = "the file cannot be read";
/// The store file is no regular file.
pub const NOT_REGULAR: &str = "the file is not a regular file";
/// The store file is over the limit.
pub const TOO_LARGE: &str = "the file is larger than 1 MiB";

/// The bytes of a file of the store, or None when it is not there. Only a regular file is read, without waiting on a
/// named pipe, and no more than one byte past the limit.
pub fn read_file_of_store(file: &str) -> Result<Option<Vec<u8>>, &'static str> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(file);
    let file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNREADABLE),
    };
    if !file.metadata().map_err(|_| UNREADABLE)?.is_file() {
        return Err(NOT_REGULAR);
    }
    let mut bytes = Vec::new();
    file.take(MAX_STORE_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() > MAX_STORE_FILE_BYTES {
        return Err(TOO_LARGE);
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;

    // test/vault.test.js: what a file of the store may be
    #[test]
    fn only_a_regular_file_of_a_bounded_size_is_read() {
        let dir = std::env::temp_dir().join(format!("ksp-store-{}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        assert_eq!(read_file_of_store(&path("none")), Ok(None));
        std::fs::write(path("whole"), vec![b'x'; MAX_STORE_FILE_BYTES]).unwrap();
        assert_eq!(
            read_file_of_store(&path("whole")).unwrap().unwrap().len(),
            MAX_STORE_FILE_BYTES
        );
        std::fs::write(path("large"), vec![b'x'; MAX_STORE_FILE_BYTES + 1]).unwrap();
        assert_eq!(read_file_of_store(&path("large")), Err(TOO_LARGE));
        assert_eq!(read_file_of_store(&path("")), Err(NOT_REGULAR));
        let pipe = std::ffi::CString::new(path("pipe")).unwrap();
        // SAFETY: mkfifo reads the text that the pointer names, which lives until it returns.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert_eq!(read_file_of_store(&path("pipe")), Err(NOT_REGULAR));
        assert_eq!(read_file_of_store(&path("whole/under")), Err(UNREADABLE));
    }
}
