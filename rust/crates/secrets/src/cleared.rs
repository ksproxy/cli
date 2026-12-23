//! Bytes of a secret that are overwritten when they are no longer used.

use std::hint::black_box;
use std::ops::Deref;

/// Bytes of a secret: a key, a passphrase, or a text that was decrypted. They are overwritten with zeros at the drop, as
/// far as safe Rust can say so; a copy that was made of them is not.
#[derive(Clone, PartialEq, Eq)]
pub struct Cleared(Vec<u8>);

impl Cleared {
    /// Takes the bytes over, without a copy.
    pub fn new(bytes: Vec<u8>) -> Self {
        Cleared(bytes)
    }

    /// Takes one line feed off the end.
    pub fn drop_line_end(&mut self) {
        if self.0.last() == Some(&b'\n') {
            self.0.pop();
        }
    }

    /// The bytes themselves, for one who keeps them.
    pub fn into_bytes(mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }

    /// The bytes as text, what is not UTF-8 replaced.
    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

impl From<String> for Cleared {
    fn from(text: String) -> Self {
        Cleared(text.into_bytes())
    }
}

impl Deref for Cleared {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for Cleared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cleared({} bytes)", self.0.len())
    }
}

impl Drop for Cleared {
    fn drop(&mut self) {
        clear(&mut self.0);
    }
}

/// Overwrites the bytes with zeros. `black_box` keeps the compiler from leaving out a write that nothing reads.
pub fn clear(bytes: &mut [u8]) {
    bytes.fill(0);
    black_box(bytes);
}

/// Overwrites a text that a JSON value holds, and leaves null.
pub fn clear_value(value: &mut serde_json::Value) {
    if let serde_json::Value::String(text) = value.take() {
        drop(Cleared::from(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bytes_are_hidden_and_cleared() {
        let mut secret = Cleared::from("s3cret-value-1".to_owned());
        assert_eq!(&*secret, b"s3cret-value-1");
        assert_eq!(format!("{secret:?}"), "Cleared(14 bytes)");
        secret.drop_line_end();
        assert_eq!(secret.text(), "s3cret-value-1");
        assert_eq!(secret.into_bytes(), b"s3cret-value-1");
        let mut bytes = *b"s3cret";
        clear(&mut bytes);
        assert_eq!(bytes, [0; 6]);
        let mut value = "s3cret".into();
        clear_value(&mut value);
        assert!(value.is_null());
    }
}
