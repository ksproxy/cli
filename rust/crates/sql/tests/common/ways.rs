//! The way out of a certificate that did not verify, for a target with a "host" of its own: CA_WAY, BUNDLE_WAY and
//! SYSTEM_WAY of test/sql-fixed.js. The second names what Rust checks it against (rust/DIFFERENCES.md).

pub const CA_FILE: &str = "the certificate was checked against the CA in \"caFile\" and the \"host\" of this target; check that \"caFile\" names the CA that signed it, and that the certificate names this host";
pub const BUNDLE: &str = "the certificate was checked against the system's CAs, those of NODE_EXTRA_CA_CERTS, the extra CAs and the \"host\" of this target; check that \"extraCaFiles\" or --extra-ca-file names the CA that signed it, name it in \"caFile\", or set \"tls\" to \"require\" or \"prefer\" to skip the check";
pub const SYSTEM: &str = "the certificate was checked against the system's CAs and the \"host\" of this target; name the CA that signed it in \"caFile\", or set \"tls\" to \"require\" or \"prefer\" to skip the check";
