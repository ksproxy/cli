//! `Error.message` of the system, as Node writes it: `ENOENT: no such file or directory, open '/x'`.

use std::io;

/// `error.code` of Node, such as `ENOENT`; None when the error is none of the system.
pub fn error_code(error: &io::Error) -> Option<&'static str> {
    Some(known(error.raw_os_error()?)?.0)
}

/// `error.message` of a failed call of `fs`: `syscall` is the name Node gives (`open`, `mkdir`, `rename`), `paths` the
/// files it names, two for a rename.
pub fn system_error(error: &io::Error, syscall: &str, paths: &[&str]) -> String {
    let Some((code, text)) = error.raw_os_error().and_then(known) else {
        return error.to_string();
    };
    let files = paths
        .iter()
        .map(|path| format!("'{path}'"))
        .collect::<Vec<_>>()
        .join(" -> ");
    let space = if files.is_empty() { "" } else { " " };
    format!("{code}: {text}, {syscall}{space}{files}")
}

// The errors of the system with the code and the words of libuv.
fn known(number: i32) -> Option<(&'static str, &'static str)> {
    Some(match number {
        libc::E2BIG => ("E2BIG", "argument list too long"),
        libc::EACCES => ("EACCES", "permission denied"),
        libc::EADDRINUSE => ("EADDRINUSE", "address already in use"),
        libc::EADDRNOTAVAIL => ("EADDRNOTAVAIL", "address not available"),
        libc::EAFNOSUPPORT => ("EAFNOSUPPORT", "address family not supported"),
        libc::EAGAIN => ("EAGAIN", "resource temporarily unavailable"),
        libc::EALREADY => ("EALREADY", "connection already in progress"),
        libc::EBADF => ("EBADF", "bad file descriptor"),
        libc::EBUSY => ("EBUSY", "resource busy or locked"),
        libc::ECANCELED => ("ECANCELED", "operation canceled"),
        libc::ECONNABORTED => ("ECONNABORTED", "software caused connection abort"),
        libc::ECONNREFUSED => ("ECONNREFUSED", "connection refused"),
        libc::ECONNRESET => ("ECONNRESET", "connection reset by peer"),
        libc::EDESTADDRREQ => ("EDESTADDRREQ", "destination address required"),
        libc::EEXIST => ("EEXIST", "file already exists"),
        libc::EFAULT => ("EFAULT", "bad address in system call argument"),
        libc::EFBIG => ("EFBIG", "file too large"),
        libc::EHOSTUNREACH => ("EHOSTUNREACH", "host is unreachable"),
        libc::EINTR => ("EINTR", "interrupted system call"),
        libc::EINVAL => ("EINVAL", "invalid argument"),
        libc::EIO => ("EIO", "i/o error"),
        libc::EISCONN => ("EISCONN", "socket is already connected"),
        libc::EISDIR => ("EISDIR", "illegal operation on a directory"),
        libc::ELOOP => ("ELOOP", "too many symbolic links encountered"),
        libc::EMFILE => ("EMFILE", "too many open files"),
        libc::EMSGSIZE => ("EMSGSIZE", "message too long"),
        libc::ENAMETOOLONG => ("ENAMETOOLONG", "name too long"),
        libc::ENETDOWN => ("ENETDOWN", "network is down"),
        libc::ENETUNREACH => ("ENETUNREACH", "network is unreachable"),
        libc::ENFILE => ("ENFILE", "file table overflow"),
        libc::ENOBUFS => ("ENOBUFS", "no buffer space available"),
        libc::ENODEV => ("ENODEV", "no such device"),
        libc::ENOENT => ("ENOENT", "no such file or directory"),
        libc::ENOMEM => ("ENOMEM", "not enough memory"),
        #[cfg(target_os = "linux")]
        libc::ENONET => ("ENONET", "machine is not on the network"),
        libc::ENOPROTOOPT => ("ENOPROTOOPT", "protocol not available"),
        libc::ENOSPC => ("ENOSPC", "no space left on device"),
        libc::ENOSYS => ("ENOSYS", "function not implemented"),
        libc::ENOTCONN => ("ENOTCONN", "socket is not connected"),
        libc::ENOTDIR => ("ENOTDIR", "not a directory"),
        libc::ENOTEMPTY => ("ENOTEMPTY", "directory not empty"),
        libc::ENOTSOCK => ("ENOTSOCK", "socket operation on non-socket"),
        libc::ENOTSUP => ("ENOTSUP", "operation not supported on socket"),
        libc::EOVERFLOW => ("EOVERFLOW", "value too large for defined data type"),
        libc::EPERM => ("EPERM", "operation not permitted"),
        libc::EPIPE => ("EPIPE", "broken pipe"),
        libc::EPROTO => ("EPROTO", "protocol error"),
        libc::EPROTONOSUPPORT => ("EPROTONOSUPPORT", "protocol not supported"),
        libc::EPROTOTYPE => ("EPROTOTYPE", "protocol wrong type for socket"),
        libc::ERANGE => ("ERANGE", "result too large"),
        libc::EROFS => ("EROFS", "read-only file system"),
        libc::ESHUTDOWN => ("ESHUTDOWN", "cannot send after transport endpoint shutdown"),
        libc::ESPIPE => ("ESPIPE", "invalid seek"),
        libc::ESRCH => ("ESRCH", "no such process"),
        libc::ETIMEDOUT => ("ETIMEDOUT", "connection timed out"),
        libc::ETXTBSY => ("ETXTBSY", "text file is busy"),
        libc::EXDEV => ("EXDEV", "cross-device link not permitted"),
        libc::ENXIO => ("ENXIO", "no such device or address"),
        libc::EMLINK => ("EMLINK", "too many links"),
        libc::EHOSTDOWN => ("EHOSTDOWN", "host is down"),
        #[cfg(target_os = "linux")]
        libc::EREMOTEIO => ("EREMOTEIO", "remote I/O error"),
        libc::ENOTTY => ("ENOTTY", "inappropriate ioctl for device"),
        libc::EILSEQ => ("EILSEQ", "illegal byte sequence"),
        libc::ESOCKTNOSUPPORT => ("ESOCKTNOSUPPORT", "socket type not supported"),
        libc::ENODATA => ("ENODATA", "no data available"),
        #[cfg(target_os = "linux")]
        libc::EUNATCH => ("EUNATCH", "protocol driver not attached"),
        libc::ENOEXEC => ("ENOEXEC", "exec format error"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use serde_json::Value;

    // The numbers of the table are those of Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn every_error_has_the_code_and_the_text_of_node() {
        let table: Vec<(i32, String, String)> =
            serde_json::from_str::<Value>(include_str!("../../tests/data/js-errors.json"))
                .map(|v| serde_json::from_value(v).unwrap())
                .unwrap();
        for (number, code, text) in table.into_iter().filter(|(n, _, _)| *n < 3000) {
            let error = io::Error::from_raw_os_error(number);
            assert_eq!(error_code(&error), Some(code.as_str()), "{number}");
            assert_eq!(
                system_error(&error, "open", &["/x"]),
                format!("{code}: {text}, open '/x'")
            );
        }
    }

    #[test]
    fn the_message_names_the_call_and_the_files() {
        let error = std::fs::read("/nonexistent/x").unwrap_err();
        assert_eq!(
            system_error(&error, "open", &["/nonexistent/x"]),
            "ENOENT: no such file or directory, open '/nonexistent/x'"
        );
        assert_eq!(
            system_error(&error, "rename", &["a", "b"]),
            "ENOENT: no such file or directory, rename 'a' -> 'b'"
        );
        assert_eq!(
            system_error(&error, "write", &[]),
            "ENOENT: no such file or directory, write"
        );
        let other = io::Error::other("strange");
        assert_eq!(error_code(&other), None);
        assert_eq!(system_error(&other, "open", &["x"]), "strange");
    }

    #[test]
    fn an_unknown_number_keeps_the_words_of_rust() {
        let error = io::Error::from_raw_os_error(9999);
        assert_eq!(system_error(&error, "open", &["x"]), error.to_string());
    }
}
