//! src/kinds/mssql/marker.js: the line that the file of a call prints after the statement. sqlcmd ends with 0 also when
//! it did not reach the end of its file, so a call passed only when this line is the last one. It is random, and signed
//! with a key of this process, so that it can be known again without remembering it, and nothing that a statement prints
//! passes for it.

use ksp_base::paths::random_bytes;
use ksp_base::rules_id::sha256;
use std::sync::OnceLock;

const PREFIX: &str = "ksproxy-end-";
/// The hex digits of the random part, and of its signature.
const DIGITS: usize = 16;
/// The block of SHA-256.
const BLOCK: usize = 64;

fn random(bytes: usize) -> Vec<u8> {
    // Node throws where the system gives no random bytes: the call fails.
    random_bytes(bytes).expect("the random source of the system")
}

fn key() -> &'static [u8] {
    static KEY: OnceLock<Vec<u8>> = OnceLock::new();
    KEY.get_or_init(|| random(32))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// HMAC-SHA256 of the text, its first 16 hex digits. The key is at most one block long.
fn sign_with(key: &[u8], text: &str) -> String {
    let pad = |with: u8| -> Vec<u8> {
        let padded = key.iter().copied().chain(std::iter::repeat(0)).take(BLOCK);
        padded.map(|byte| byte ^ with).collect()
    };
    let hash = |data: Vec<u8>| sha256(&data).expect("SHA-256");
    let inner = hash([pad(0x36), text.as_bytes().to_vec()].concat());
    let outer = hash([pad(0x5c), inner.to_vec()].concat());
    let mut signature = hex(&outer);
    signature.truncate(DIGITS);
    signature
}

fn sign(random: &str) -> String {
    sign_with(key(), random)
}

/// A new marker line.
pub fn new_marker() -> String {
    let random = hex(&random(8));
    format!("{PREFIX}{random}-{}", sign(&random))
}

fn is_marker(line: &str) -> bool {
    let digits = |part: &str| part.len() == DIGITS && part.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let Some((random, signature)) = line.strip_prefix(PREFIX).and_then(|rest| rest.split_once('-')) else {
        return false;
    };
    if !digits(random) || !digits(signature) {
        return false;
    }
    // In a time that does not tell how much of it is right.
    let differs = sign(random)
        .bytes()
        .zip(signature.bytes())
        .fold(0, |all, (a, b)| all | (a ^ b));
    differs == 0
}

/// The output as lines, without the empty ones at its end, and the line at its end.
fn last_line(stdout: &str) -> (Vec<&str>, &str) {
    let mut lines: Vec<&str> = stdout.split('\n').collect();
    while lines.last() == Some(&"") {
        lines.pop();
    }
    let last = lines.pop().unwrap_or_default();
    (lines, last)
}

/// Whether a finished run passed.
pub fn passed(exit_code: i32, stdout: &str) -> bool {
    exit_code == 0 && is_marker(last_line(stdout).1)
}

/// The output without the marker line.
pub fn clean_stdout(stdout: String) -> String {
    let (before, last) = last_line(&stdout);
    if !is_marker(last) {
        return stdout;
    }
    before.iter().map(|line| format!("{line}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // What createHmac('sha256', Buffer of 0..31).update(text) of Node gives.
    #[test]
    fn the_signature_is_that_of_node() {
        let key: Vec<u8> = (0..32).collect();
        assert_eq!(sign_with(&key, "0123456789abcdef"), "75de808a0aacf75b");
    }

    #[test]
    fn a_marker_is_known_again_and_is_another_each_time() {
        let marker = new_marker();
        assert!(passed(0, &format!("{marker}\n")));
        assert!(!passed(1, &format!("{marker}\n")));
        assert_eq!(clean_stdout(format!("row\n{marker}\n\n")), "row\n");
        assert_eq!(clean_stdout(format!("{marker}\n")), "");
        assert_eq!(clean_stdout(format!("{marker}\nmore\n")), format!("{marker}\nmore\n"));
        assert_ne!(new_marker(), marker);
    }

    #[test]
    fn a_line_that_only_looks_like_a_marker_is_not_one() {
        let forged = "ksproxy-end-0123456789abcdef-0123456789abcdef\n";
        assert!(!passed(0, forged));
        assert_eq!(clean_stdout(forged.to_owned()), forged);
        assert_eq!(clean_stdout(String::new()), "");
        assert!(!passed(0, ""));
    }
}
