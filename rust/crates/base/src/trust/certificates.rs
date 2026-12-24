//! The extra CA files of the inventory (`src/trust.js`): the certificates of a proxy that signs TLS with its own root
//! CA, trusted by every TLS connection on top of the usual CAs, and the bundle of them for psql, mysql and sqlcmd.

use super::{FileProblem, MAX_FILE_BYTES, ReadError, read_limited_file};
use crate::http::tls::add_extra_cas;
use crate::js::{base64_decode, base64_encode};
use crate::paths::write_file_atomic;
use crate::time::{iso_string, now_ms};
use crate::{Env, js};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use x509_cert::Certificate as X509;
use x509_cert::der::asn1::ObjectIdentifier;
use x509_cert::der::{Decode, Reader, SliceReader, Tag, Tagged};

/// The name of the bundle file in a session folder.
pub const BUNDLE_FILE: &str = "extra-ca-bundle.pem";

const SOON_MS: i64 = 30 * 86_400_000;
const PLAIN_BEGIN: &str = "-----BEGIN CERTIFICATE-----";

/// A refusal of the extra CA files. `added` is set when the certificates were added all the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustError {
    pub message: String,
    pub added: bool,
}

impl std::fmt::Display for TrustError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TrustError {}

fn refused(message: String) -> TrustError {
    TrustError { message, added: false }
}

/// An extra CA file as `validateInventory` gives it: as written in the inventory, and the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaFile {
    pub written: String,
    pub path: String,
}

/// A certificate of an extra CA file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// The clean PEM text.
    pub pem: String,
    /// The common name of its subject, else the whole subject, else a name made from its fingerprint.
    pub name: String,
    /// The end date, in ms since 1970.
    pub not_after: i64,
    pub written: String,
}

/// The text of an extra CA file, as UTF-8; an extra CA file is never a pipe.
pub fn read_ca_text(path: &str) -> Result<String, ReadError> {
    let bytes = read_limited_file(path, false, MAX_FILE_BYTES)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The certificates of the files, in order, a file named twice read once.
pub fn read_extra_cas(
    files: &[CaFile],
    read: impl Fn(&str) -> Result<String, ReadError>,
) -> Result<Vec<Certificate>, TrustError> {
    let mut seen = HashSet::new();
    let mut certificates = Vec::new();
    for CaFile { written, path } in files {
        if !seen.insert(path) {
            continue;
        }
        let problem = |why: &str| refused(format!("extra CA file {written}: {why}"));
        let text = read(path).map_err(|error| match error {
            ReadError::File(FileProblem(why)) => problem(&why),
            ReadError::System(..) => problem("cannot be read"),
        })?;
        let blocks = blocks(&text);
        if blocks.is_empty() {
            return Err(problem("holds no certificate"));
        }
        for block in blocks {
            let read = certificate(block, written);
            certificates.push(read.ok_or_else(|| problem("holds a certificate that cannot be read"))?);
        }
    }
    Ok(certificates)
}

// Where a line "-----KIND <anything but "-" and line ends>CERTIFICATE-----" starts at or after `from`, and where it ends.
fn marker(text: &str, from: usize, kind: &str) -> Option<(usize, usize)> {
    let opening = format!("-----{kind} ");
    let mut from = from;
    while let Some(found) = text.get(from..)?.find(&opening) {
        let start = from + found;
        let words = start + opening.len();
        let rest = text.get(words..)?;
        let length = rest.find(['-', '\r', '\n']).unwrap_or(rest.len());
        let (label, after) = rest.split_at(length);
        if label.ends_with("CERTIFICATE") && after.starts_with("-----") {
            return Some((start, words + length + 5));
        }
        from = start + 1;
    }
    None
}

// Each certificate block of a PEM text, of any sort that ends in CERTIFICATE: from its begin line up to its end line,
// or, when no end line comes first, up to the next begin line of any sort or the end of the text. So a block with no end
// line cannot hide the certificate after it.
fn blocks(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some((start, body)) = marker(text, at, "BEGIN") {
        let next = text
            .get(body..)
            .and_then(|rest| rest.find("-----BEGIN "))
            .map_or(text.len(), |n| body + n);
        let end = marker(text, body, "END")
            .filter(|&(end, _)| end <= next)
            .map_or(next, |(_, after)| after);
        found.push(text.get(start..end).unwrap_or_default());
        at = end;
    }
    found
}

// One PEM block, as OpenSSL reads it after its begin line "-----BEGIN name-----": its bytes, and whether it has a
// header. None where OpenSSL fails: no end line of the same name, no data, data that is no base64, or a second blank
// line. What stands before the first blank line is the header.
fn pem_block<'a>(name: &str, lines: &mut impl Iterator<Item = &'a str>) -> Option<(Vec<u8>, bool)> {
    let end = format!("-----END {name}-----");
    let (mut header, mut data, mut blank) = (false, String::new(), false);
    loop {
        let line = trimmed(lines.next()?);
        if line.starts_with("-----END ") {
            if line != end {
                return None;
            }
            break;
        }
        if line.is_empty() {
            if blank {
                return None;
            }
            blank = true;
            header = !data.is_empty();
            data.clear();
        } else {
            // Blanks, tabs and carriage returns are passed over; any other sign stays, and is no base64.
            data.extend(line.chars().filter(|c| !matches!(c, ' ' | '\t' | '\r')));
        }
    }
    // The base64 ends at the first "-".
    let body = data.split('-').next().unwrap_or_default();
    let digits = body.trim_end_matches('=');
    let base64 = |b: u8| b.is_ascii_alphanumeric() || b == b'+' || b == b'/';
    let whole = body.len().is_multiple_of(4) && body.len() - digits.len() <= 2 && digits.bytes().all(base64);
    (whole && !body.is_empty()).then(|| (base64_decode(body), header))
}

// A line as OpenSSL looks at it: without the blanks and control characters at its end, and without bytes above ASCII
// there, which its signed characters take for such.
fn trimmed(line: &str) -> &str {
    line.trim_end_matches(|c: char| c <= ' ' || !c.is_ascii())
}

// The certificate at the start of the bytes, its own bytes, and whether nothing follows it.
fn read_der(bytes: &[u8]) -> Option<(X509, &[u8], bool)> {
    let mut reader = SliceReader::new(bytes).ok()?;
    let read = X509::decode(&mut reader).ok()?;
    let used = usize::try_from(reader.position()).ok()?;
    Some((read, bytes.get(..used)?, reader.is_finished()))
}

// The DER bytes of a plain CERTIFICATE block, as `new X509Certificate` of Node takes its PEM form.
fn der_of(block: &str) -> Option<Vec<u8>> {
    let mut lines = block.split('\n');
    if trimmed(lines.next()?) != PLAIN_BEGIN {
        return None;
    }
    let (der, header) = pem_block("CERTIFICATE", &mut lines)?;
    (!header).then_some(der)
}

fn certificate(block: &str, written: &str) -> Option<Certificate> {
    let bytes = der_of(block)?;
    // Nothing follows the certificate.
    let (read, der, _) = read_der(&bytes).filter(|(_, _, whole)| *whole)?;
    let encoded = base64_encode(der);
    let mut pem = format!("{PLAIN_BEGIN}\n");
    for line in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(line).ok()?);
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    let tbs = read.tbs_certificate();
    let not_after = tbs.validity().not_after.to_unix_duration().as_secs();
    Some(Certificate {
        pem,
        name: name_of(&read, der),
        not_after: i64::try_from(not_after).ok()?.checked_mul(1000)?,
        written: written.to_owned(),
    })
}

// The short names that OpenSSL writes for the attributes of a name.
const SHORT_NAMES: [(&str, &str); 35] = [
    ("2.5.4.51", "houseIdentifier"),
    ("2.5.4.3", "CN"),
    ("2.5.4.4", "SN"),
    ("2.5.4.5", "serialNumber"),
    ("2.5.4.6", "C"),
    ("2.5.4.7", "L"),
    ("2.5.4.8", "ST"),
    ("2.5.4.9", "street"),
    ("2.5.4.10", "O"),
    ("2.5.4.11", "OU"),
    ("2.5.4.12", "title"),
    ("2.5.4.13", "description"),
    ("2.5.4.15", "businessCategory"),
    ("2.5.4.16", "postalAddress"),
    ("2.5.4.17", "postalCode"),
    ("2.5.4.18", "postOfficeBox"),
    ("2.5.4.20", "telephoneNumber"),
    ("2.5.4.41", "name"),
    ("2.5.4.42", "GN"),
    ("2.5.4.43", "initials"),
    ("2.5.4.44", "generationQualifier"),
    ("2.5.4.45", "x500UniqueIdentifier"),
    ("2.5.4.46", "dnQualifier"),
    ("2.5.4.65", "pseudonym"),
    ("2.5.4.97", "organizationIdentifier"),
    ("0.9.2342.19200300.100.1.1", "UID"),
    ("0.9.2342.19200300.100.1.3", "mail"),
    ("0.9.2342.19200300.100.1.25", "DC"),
    ("1.2.840.113549.1.9.1", "emailAddress"),
    ("1.2.840.113549.1.9.2", "unstructuredName"),
    ("1.2.840.113549.1.9.8", "unstructuredAddress"),
    ("1.3.6.1.4.1.311.60.2.1.1", "jurisdictionL"),
    ("1.3.6.1.4.1.311.60.2.1.2", "jurisdictionST"),
    ("1.3.6.1.4.1.311.60.2.1.3", "jurisdictionC"),
    ("2.5.4.14", "searchGuide"),
];

fn short_name(oid: ObjectIdentifier) -> String {
    let dotted = oid.to_string();
    let known = SHORT_NAMES.iter().find(|(id, _)| *id == dotted);
    known.map_or(dotted, |(_, name)| (*name).to_owned())
}

// The text of a value, whatever string type holds it.
fn text_of(tag: Tag, bytes: &[u8]) -> String {
    match tag {
        // BMPString: code units of 2 bytes.
        Tag::BmpString => {
            let units = bytes
                .chunks_exact(2)
                .map(|two| two.iter().fold(0, |n, &b| n << 8 | u16::from(b)));
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        Tag::Utf8String => String::from_utf8_lossy(bytes).into_owned(),
        // T61String and the plain ones: each byte is a character.
        _ => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

// A value as OpenSSL writes it for Node: the signs of RFC 2253, a "#" at the start and a space at an end with a "\",
// control characters as "\XX".
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let last = text.chars().count();
    for (at, c) in text.chars().enumerate() {
        match c {
            ',' | '+' | '"' | '<' | '>' | ';' | '\\' => out.extend(['\\', c]),
            // A value of one sign counts as its end alone, so a "#" there stays.
            '#' if at == 0 && last > 1 => out.push_str("\\#"),
            ' ' if at == 0 || at + 1 == last => out.push_str("\\ "),
            c if c < ' ' || c == '\u{7f}' => out.push_str(&format!("\\{:02X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

// The subject as `certificate.subject` of Node has it: a line for each part, "name=value", the values of one part with
// " + " between them.
fn subject_of(certificate: &X509) -> Vec<String> {
    let parts = certificate.tbs_certificate().subject().iter_rdn();
    parts
        .map(|part| {
            let values = part.iter().map(|one| {
                let text = text_of(one.value.tag(), one.value.value());
                format!("{}={}", short_name(one.oid), escaped(&text))
            });
            values.collect::<Vec<_>>().join(" + ")
        })
        .collect()
}

// The name of a certificate for the owner.
fn name_of(certificate: &X509, der: &[u8]) -> String {
    let lines = subject_of(certificate);
    if lines.is_empty() {
        let print = Sha256::digest(der)
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>();
        return format!("certificate {print}");
    }
    let joined = lines.join("\n");
    let common = joined.split('\n').find_map(|line| line.strip_prefix("CN="));
    common.map_or_else(|| lines.join(", "), str::to_owned)
}

/// Whether a certificate has expired at `now`, in ms since 1970.
pub fn has_expired(certificate: &Certificate, now: i64) -> bool {
    certificate.not_after < now
}

/// One line per certificate for the owner: its name, its end date in UTC, the file as written, and a warning when it has
/// expired or ends within 30 days, since Node refuses an expired root.
pub fn trust_lines(certificates: &[Certificate], now: i64) -> Vec<String> {
    certificates
        .iter()
        .map(|certificate| {
            let Certificate {
                name,
                not_after,
                written,
                ..
            } = certificate;
            let end = iso_string(*not_after);
            let day = end.split('T').next().unwrap_or_default();
            let line = format!("extra CA: {name}, until {day} (from {written})");
            if has_expired(certificate, now) {
                format!("{line}, expired")
            } else if *not_after <= now + SOON_MS {
                format!("{line}, expires within 30 days")
            } else {
                line
            }
        })
        .collect()
}

/// What `apply_extra_cas` found, for the bundle of psql, mysql and sqlcmd: the default CAs of before, the CAs of the system and
/// the PEM texts of those added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trusted {
    pub before: Vec<String>,
    pub system: Vec<String>,
    pub certificates: Vec<String>,
}

fn pem_of_der(der: &[u8]) -> String {
    let encoded = base64_encode(der);
    let lines = encoded
        .as_bytes()
        .chunks(64)
        .map(|line| String::from_utf8_lossy(line).into_owned());
    format!(
        "{PLAIN_BEGIN}\n{}\n-----END CERTIFICATE-----\n",
        lines.collect::<Vec<_>>().join("\n")
    )
}

/// The DER of each certificate that Node reads of a file of `NODE_EXTRA_CA_CERTS`: every block is read, one that is no
/// certificate is passed over, and the first that cannot be read ends the file. For the TLS connections and the bundle.
pub(crate) fn extra_cas(text: &str) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    // Node's read takes a line for what stands before its byte 0, and a line that begins with one for the end.
    let ended = |line: &&str| !line.starts_with('\0');
    let mut lines = text
        .split('\n')
        .take_while(ended)
        .map(|line| line.split('\0').next().unwrap_or_default());
    // A byte order mark is taken away from the first line that the read of each block looks at.
    let mut first = true;
    while let Some(line) = lines.next() {
        let line = if first {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        first = false;
        let line = trimmed(line);
        let Some(name) = line
            .strip_prefix("-----BEGIN ")
            .and_then(|rest| rest.strip_suffix("-----"))
        else {
            continue;
        };
        first = true;
        let Some((bytes, header)) = pem_block(name, &mut lines) else {
            break;
        };
        if name == "CERTIFICATE" || name == "X509 CERTIFICATE" {
            match read_der(&bytes).filter(|_| !header) {
                Some((_, der, _)) => found.push(der.to_vec()),
                None => break,
            }
        }
    }
    found
}

// The CAs of the system's store. None at all with an error is a failure, as a bundle without them could trust less than
// psql and mysql trust without the extra CAs.
fn system_cas() -> Result<Vec<String>, TrustError> {
    let found = rustls_native_certs::load_native_certs();
    if let (true, Some(error)) = (found.certs.is_empty(), found.errors.first()) {
        return Err(TrustError {
            message: format!("the system's CAs could not be read for the bundle of psql, mysql and sqlcmd: {error}"),
            added: true,
        });
    }
    Ok(found.certs.iter().map(|der| pem_of_der(der)).collect())
}

// The CAs that the environment of this process already trusts besides the built-in ones: `NODE_EXTRA_CA_CERTS`, and the
// system's under `--use-system-ca`. The built-in CAs are not at hand as certificates (rust/DIFFERENCES.md).
fn default_cas(env: &Env) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(file) = env.get("NODE_EXTRA_CA_CERTS").filter(|file| !file.is_empty())
        && let Ok(text) = read_ca_text(file)
    {
        found.extend(extra_cas(&text).iter().map(|der| pem_of_der(der)));
    }
    let option = env
        .get("NODE_OPTIONS")
        .is_some_and(|all| js::split_space(all).contains(&"--use-system-ca"));
    if option || env.get("NODE_USE_SYSTEM_CA").is_some_and(|value| value == "1") {
        found.extend(system_cas().unwrap_or_default());
    }
    found
}

/// The one place that changes what the process trusts, for start, startMany and doctor: reads the files, says a line for
/// each certificate, adds them to every later TLS connection of the process (once only), then reads the CAs of the
/// system. With no file nothing is read, said or set, and it gives None.
pub fn apply_extra_cas(files: &[CaFile], env: &Env, say: &dyn Fn(&str)) -> Result<Option<Trusted>, TrustError> {
    if files.is_empty() {
        return Ok(None);
    }
    let certificates = read_extra_cas(files, read_ca_text)?;
    for line in trust_lines(&certificates, now_ms()) {
        say(&line);
    }
    let pems: Vec<&str> = certificates.iter().map(|one| one.pem.as_str()).collect();
    let before = default_cas(env);
    add_extra_cas(&pems).map_err(refused)?;
    Ok(Some(Trusted {
        before,
        system: system_cas()?,
        certificates: pems.into_iter().map(str::to_owned).collect(),
    }))
}

/// The text of a bundle file for a client that takes a CA file: the PEM texts of before, then those of the system, then
/// those added, each ending with a newline, each once.
pub fn bundle_text(trusted: &Trusted) -> String {
    let mut seen = HashSet::new();
    let all = trusted
        .before
        .iter()
        .chain(&trusted.system)
        .chain(&trusted.certificates);
    all.map(|pem| {
        if pem.ends_with('\n') {
            pem.clone()
        } else {
            format!("{pem}\n")
        }
    })
    .filter(|pem| seen.insert(pem.clone()))
    .collect()
}

/// Writes the bundle into the folder `dir`, mode 0600, and gives its path. With nothing trusted nothing is written.
pub fn write_bundle(dir: &str, trusted: Option<&Trusted>) -> Result<Option<String>, String> {
    let Some(trusted) = trusted else {
        return Ok(None);
    };
    let file = js::path::join(&[dir, BUNDLE_FILE]);
    write_file_atomic(&file, bundle_text(trusted).as_bytes(), || true)?;
    Ok(Some(file))
}

/// Removes the bundle from the folder when it is there; a failure is left.
pub fn remove_bundle(dir: &str) {
    std::fs::remove_file(js::path::join(&[dir, BUNDLE_FILE])).ok();
}

#[cfg(test)]
mod tests;
