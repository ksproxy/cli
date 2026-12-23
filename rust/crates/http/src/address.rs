//! What this part needs of src/checks.js for the address of a target, and that `ksp-base` does not have yet. Each one hides more or refuses, and none gives a wrong value; this
//! module goes when they are there. CASES.md lists the tests that wait.

/// `shownAddress`: the address with the pieces that look like a secret hidden. Until it is there, nothing of it.
pub(crate) fn shown_address(_href: &str) -> String {
    "(the address cannot be shown yet)".to_owned()
}

/// `addressHidden`: the texts of the address to hide in an answer. Until it is there, the whole address.
pub(crate) fn address_hidden(href: &str) -> Vec<String> {
    vec![href.to_owned()]
}

/// `plainHttpWarnings` and `addressWarnings`. Until they are there, no warning.
pub(crate) fn address_warnings(_href: &str, _field: &str, _why: &str) -> Vec<String> {
    Vec::new()
}
