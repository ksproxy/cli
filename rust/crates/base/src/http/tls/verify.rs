//! The check of a server's certificate. The TLS library does the work (signatures, dates, the chain to a root, the
//! name); this asks beside it what OpenSSL and Node ask and it does not: what each certificate of the chain may be used
//! for, who may sign, how long a chain may be, and the name as Node matches it. A certificate that signed itself and is
//! among the CAs given is taken as the server's own, as Node takes it.
//!
//! Every refusal is `Error::General` with the code that Node gives the failure, for `reach_reason` and the doctor check.

use crate::http::tls::name;
use aws_lc_rs::signature::{UnparsedPublicKey, VerificationAlgorithm};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, Der, ServerName, TrustAnchor, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use std::net::IpAddr;
use std::sync::Arc;
use x509_cert::Certificate;
use x509_cert::der::asn1::ObjectIdentifier;
use x509_cert::der::oid::AssociatedOid;
use x509_cert::der::{AnyRef, Decode, Encode, SliceReader, Tag, Tagged};
use x509_cert::ext::pkix::constraints::NameConstraints;
use x509_cert::ext::pkix::crl::CrlDistributionPoints;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, CertificatePolicies, ExtendedKeyUsage, KeyUsage, SubjectAltName};
use x509_cert::name::Name;
use x509_cert::spki::SubjectPublicKeyInfoRef;

const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";
const NETSCAPE_TYPE: &str = "2.16.840.1.113730.1.1";
/// The most certificates that a chain is followed through, and the most that are asked on all ways up together: a
/// server that sends many of one name cannot make the walk work for long.
const MAX_DEPTH: usize = 10;
const MAX_STEPS: usize = 100;

/// A certificate of the server, or a CA that was given, with what is asked of it.
#[derive(Debug)]
struct Known {
    der: CertificateDer<'static>,
    cert: Certificate,
    /// The names as they are compared (`compared`).
    subject: Vec<u8>,
    issuer: Vec<u8>,
    /// The names as they are written, in DER.
    subject_der: Vec<u8>,
    issuer_der: Vec<u8>,
}

/// A name as OpenSSL compares it: the text of each part in one form, whatever type of string holds it, with letters of
/// ASCII in lower case and runs of spaces as one.
fn compared(name: &Name) -> Vec<u8> {
    let mut out = Vec::new();
    for part in name.iter_rdn() {
        for one in part.iter() {
            out.extend(one.oid.to_string().into_bytes());
            let bytes = one.value.value();
            let text = match one.value.tag() {
                Tag::Utf8String | Tag::PrintableString | Tag::Ia5String => String::from_utf8(bytes.to_vec()).ok(),
                Tag::TeletexString => Some(bytes.iter().map(|&b| char::from(b)).collect()),
                Tag::BmpString => {
                    let units = bytes
                        .chunks_exact(2)
                        .filter_map(|pair| pair.try_into().ok().map(u16::from_be_bytes));
                    char::decode_utf16(units).collect::<Result<String, _>>().ok()
                }
                _ => None,
            };
            match text {
                Some(text) => {
                    let words = text.split(|c: char| c.is_ascii_whitespace()).filter(|w| !w.is_empty());
                    out.push(b'=');
                    out.extend(words.collect::<Vec<_>>().join(" ").to_ascii_lowercase().into_bytes());
                }
                // Another type of value counts as its bytes.
                None => {
                    out.push(b'#');
                    out.extend(bytes);
                }
            }
            out.push(0);
        }
        out.push(1);
    }
    out
}

impl Known {
    fn read(der: &CertificateDer<'_>) -> Option<Known> {
        let cert = Certificate::from_der(der).ok()?;
        let names = cert.tbs_certificate();
        let (subject, issuer) = (compared(names.subject()), compared(names.issuer()));
        let subject_der = names.subject().to_der().ok()?;
        let issuer_der = names.issuer().to_der().ok()?;
        Some(Known {
            der: der.clone().into_owned(),
            cert,
            subject,
            issuer,
            subject_der,
            issuer_der,
        })
    }

    fn signed_itself(&self) -> bool {
        self.subject == self.issuer
    }

    fn extension<'a, T: Decode<'a> + AssociatedOid>(&'a self) -> Result<Option<T>, &'static str> {
        let found = self.cert.tbs_certificate().get_extension::<T>();
        found
            .map(|found| found.map(|(_, value)| value))
            .map_err(|_| "UNSPECIFIED")
    }

    /// Why it is not valid at `now`.
    fn out_of_date(&self, now: UnixTime) -> Option<&'static str> {
        let validity = self.cert.tbs_certificate().validity();
        let now = now.as_secs();
        if validity.not_after.to_unix_duration().as_secs() < now {
            return Some("CERT_HAS_EXPIRED");
        }
        (validity.not_before.to_unix_duration().as_secs() > now).then_some("CERT_NOT_YET_VALID")
    }

    /// An extended key usage, when there is one, has to name TLS servers: in each certificate of the chain.
    fn for_servers(&self) -> Result<(), &'static str> {
        let uses = self.extension::<ExtendedKeyUsage>()?;
        match uses {
            Some(uses) if !uses.0.iter().any(|one| one.to_string() == SERVER_AUTH) => Err("INVALID_PURPOSE"),
            _ => Ok(()),
        }
    }

    /// No extension that has to be understood is one that is not looked at here.
    fn nothing_unknown(&self) -> Result<(), &'static str> {
        let known = [
            BasicConstraints::OID,
            KeyUsage::OID,
            ExtendedKeyUsage::OID,
            SubjectAltName::OID,
            // For a CA: the library holds to the name constraints, and OpenSSL knows the other two.
            NameConstraints::OID,
            CertificatePolicies::OID,
            CrlDistributionPoints::OID,
        ];
        let extensions = self.cert.tbs_certificate().extensions();
        let odd = extensions
            .into_iter()
            .flatten()
            .any(|one| one.critical && !known.contains(&one.extn_id));
        if odd { Err("UNSPECIFIED") } else { Ok(()) }
    }

    /// What a server's own certificate may be used for.
    fn may_serve(&self) -> Result<(), &'static str> {
        self.for_servers()?;
        if let Some(usage) = self.extension::<KeyUsage>()?
            && !(usage.digital_signature() || usage.key_encipherment() || usage.key_agreement())
        {
            return Err("INVALID_PURPOSE");
        }
        let extensions = self.cert.tbs_certificate().extensions();
        let kind = extensions
            .into_iter()
            .flatten()
            .find(|one| one.extn_id.to_string() == NETSCAPE_TYPE);
        // A bit string whose second bit says "TLS server".
        match kind.map(|one| one.extn_value.as_bytes()) {
            Some([3, 2, _, bits]) if bits & 0x40 != 0 => Ok(()),
            Some(_) => Err("INVALID_PURPOSE"),
            None => Ok(()),
        }
    }

    /// What a certificate needs to have signed the one below it, with `below` CA certificates between it and the
    /// server's.
    fn may_sign(&self, below: usize) -> Result<(), &'static str> {
        self.for_servers()?;
        let usage = self.extension::<KeyUsage>()?;
        if usage.as_ref().is_some_and(|usage| !usage.key_cert_sign()) {
            return Err("UNSPECIFIED");
        }
        match self.extension::<BasicConstraints>()? {
            Some(basic) if !basic.ca => Err("INVALID_PURPOSE"),
            Some(basic) if basic.path_len_constraint.is_some_and(|most| below > usize::from(most)) => {
                Err("PATH_LENGTH_EXCEEDED")
            }
            Some(_) => Ok(()),
            None if usage.is_some() => Ok(()),
            // The oldest form has no extensions, and a root of it says nothing.
            None if self.cert.tbs_certificate().version() == x509_cert::Version::V1 && self.signed_itself() => Ok(()),
            None => Err("INVALID_PURPOSE"),
        }
    }

    fn names(&self) -> Result<(Vec<String>, Vec<IpAddr>), &'static str> {
        let (mut dns, mut ips) = (Vec::new(), Vec::new());
        for entry in self
            .extension::<SubjectAltName>()?
            .map(|names| names.0)
            .unwrap_or_default()
        {
            match entry {
                GeneralName::DnsName(name) => dns.push(name.as_str().to_owned()),
                GeneralName::IpAddress(bytes) => {
                    let bytes = bytes.as_bytes();
                    let v4 = <[u8; 4]>::try_from(bytes).map(IpAddr::from);
                    ips.extend(v4.or_else(|_| <[u8; 16]>::try_from(bytes).map(IpAddr::from)));
                }
                _ => {}
            }
        }
        Ok((dns, ips))
    }
}

/// What a name in DER holds, without its header: the form of the names of the roots of the TLS library.
fn contents(name: &[u8]) -> &[u8] {
    match name {
        [_, length, rest @ ..] if *length < 0x80 => rest,
        [_, length, rest @ ..] => rest.get(usize::from(length & 0x7f)..).unwrap_or_default(),
        _ => name,
    }
}

#[derive(Debug)]
pub(super) struct Verifier {
    /// `None` when there is no root at all, which the library does not take.
    usual: Option<Arc<WebPkiServerVerifier>>,
    /// The roots of `usual`, and for each CA given that is among them its place in `anchors` and among the roots.
    roots: Vec<TrustAnchor<'static>>,
    placed: Vec<(usize, usize)>,
    provider: Arc<CryptoProvider>,
    /// The host as it was asked for.
    host: String,
    /// The CAs given that signed themselves: a chain may end at one, while it is valid.
    anchors: Vec<Known>,
    /// The other certificates given: a chain may pass through one.
    others: Vec<Known>,
}

impl Verifier {
    /// The check for `host`, with the built-in roots and the CAs `given`, at the time `now`.
    pub(super) fn new(
        host: &str,
        given: &[CertificateDer<'static>],
        provider: Arc<CryptoProvider>,
        now: UnixTime,
    ) -> Result<Verifier, Error> {
        Verifier::with_roots(host, webpki_roots::TLS_SERVER_ROOTS.to_vec(), given, provider, now)
    }

    /// The check for `host` with the CAs `given` alone, as the option `ca` of Node.
    pub(super) fn only(
        host: &str,
        given: &[CertificateDer<'static>],
        provider: Arc<CryptoProvider>,
        now: UnixTime,
    ) -> Result<Verifier, Error> {
        Verifier::with_roots(host, Vec::new(), given, provider, now)
    }

    fn with_roots(
        host: &str,
        builtin: Vec<TrustAnchor<'static>>,
        given: &[CertificateDer<'static>],
        provider: Arc<CryptoProvider>,
        now: UnixTime,
    ) -> Result<Verifier, Error> {
        let mut roots = RootCertStore { roots: builtin };
        let (anchors, others): (Vec<Known>, Vec<Known>) =
            given.iter().filter_map(Known::read).partition(Known::signed_itself);
        let mut placed = Vec::new();
        for (at, anchor) in anchors.iter().enumerate() {
            // One that is out of date, or that the library cannot read, is left out.
            if anchor.out_of_date(now).is_none() && roots.add(anchor.der.clone()).is_ok() {
                placed.push((at, roots.roots.len() - 1));
            }
        }
        let kept = roots.roots.clone();
        let usual = if kept.is_empty() {
            None
        } else {
            let usual = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .map_err(|error| Error::General(error.to_string()))?;
            Some(usual)
        };
        Ok(Verifier {
            usual,
            roots: kept,
            placed,
            provider,
            host: host.to_owned(),
            anchors,
            others,
        })
    }

    /// The check of the library with each given CA once more under every other writing of its name that a certificate
    /// of the chain names it by: OpenSSL compares the text of names, the library their bytes. The signature is checked
    /// all the same. `None` when no name is written in two ways.
    fn with_other_writings(&self, chain: &[&Known]) -> Option<Arc<WebPkiServerVerifier>> {
        let mut roots = self.roots.clone();
        for &(at, place) in &self.placed {
            let (Some(anchor), Some(root)) = (self.anchors.get(at), self.roots.get(place)) else {
                continue;
            };
            for one in chain
                .iter()
                .filter(|one| one.issuer == anchor.subject && one.issuer_der != anchor.subject_der)
            {
                let mut again = root.clone();
                again.subject = Der::from(contents(&one.issuer_der).to_vec());
                roots.push(again);
            }
        }
        if roots.len() == self.roots.len() {
            return None;
        }
        let roots = Arc::new(RootCertStore { roots });
        WebPkiServerVerifier::builder_with_provider(roots, self.provider.clone())
            .build()
            .ok()
    }

    /// Asks of every CA that could stand above `current`, by its name, what it may do, and so on upwards: the library
    /// has checked the signatures, but it does not say which of two CAs of one name it took, so the first that may not
    /// refuses the chain. `way` holds the middles below, `steps` counts the middles asked.
    fn walk<'a>(
        &'a self,
        current: &Known,
        sent: &'a [Known],
        now: UnixTime,
        way: &mut Vec<&'a Known>,
        steps: &mut usize,
    ) -> Result<(), &'static str> {
        let below = way.len();
        let named = |one: &&Known| one.subject == current.issuer;
        for anchor in self.anchors.iter().filter(named) {
            if anchor.out_of_date(now).is_none() {
                anchor.may_sign(below)?;
                anchor.nothing_unknown()?;
            }
        }
        for one in sent.iter().chain(&self.others).filter(named) {
            let seen = one.der == current.der || way.iter().any(|known| known.der == one.der);
            if seen || self.anchors.iter().any(|anchor| anchor.der == one.der) {
                continue;
            }
            *steps += 1;
            if *steps > MAX_STEPS || below >= MAX_DEPTH {
                return Err("UNSPECIFIED");
            }
            one.may_sign(below)?;
            way.push(one);
            self.walk(one, sent, now, way, steps)?;
            way.pop();
        }
        Ok(())
    }

    /// The code for a chain that reaches no root.
    fn no_root(&self, leaf: &Known, sent: &[Known], now: UnixTime) -> &'static str {
        let (mut current, mut steps, mut passed_given) = (leaf, 0, false);
        while steps < MAX_DEPTH {
            // A CA that was given for this chain, and is not valid now.
            let dated = self
                .anchors
                .iter()
                .filter(|one| one.subject == current.issuer)
                .find_map(|one| one.out_of_date(now));
            if let Some(code) = dated {
                return code;
            }
            if current.signed_itself() {
                return if steps == 0 {
                    "DEPTH_ZERO_SELF_SIGNED_CERT"
                } else {
                    "SELF_SIGNED_CERT_IN_CHAIN"
                };
            }
            let named = |one: &&Known| one.subject == current.issuer;
            let given = self.others.iter().find(named);
            passed_given |= given.is_some();
            match given.or_else(|| sent.iter().find(named)) {
                Some(next) => current = next,
                None => break,
            }
            steps += 1;
        }
        if passed_given {
            "UNABLE_TO_GET_ISSUER_CERT"
        } else if steps == 0 {
            "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
        } else {
            "UNABLE_TO_GET_ISSUER_CERT_LOCALLY"
        }
    }

    fn judge(
        &self,
        cert: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<(), &'static str> {
        let leaf = Known::read(cert).ok_or("UNSPECIFIED")?;
        let sent: Vec<Known> = intermediates.iter().filter_map(Known::read).collect();
        let own = leaf.signed_itself() && self.anchors.iter().any(|one| one.der == *cert);
        if own && let Some(code) = leaf.out_of_date(now) {
            return Err(code);
        }
        // Only what was read here: a certificate that the library reads and this does not would sign with nobody asking
        // what it may do.
        let mut all: Vec<CertificateDer<'_>> = sent.iter().map(|one| one.der.clone()).collect();
        all.extend(self.others.iter().map(|one| one.der.clone()));
        let chain: Vec<&Known> = std::iter::once(&leaf).chain(&sent).chain(&self.others).collect();
        let other = self.with_other_writings(&chain);
        let Some(library) = other.as_ref().or(self.usual.as_ref()) else {
            return Err(self.no_root(&leaf, &sent, now));
        };
        let walk = || self.walk(&leaf, &sent, now, &mut Vec::new(), &mut 0);
        if let Err(error) = library.verify_server_cert(cert, &all, server_name, ocsp, now) {
            let Error::InvalidCertificate(why) = error else {
                return Err("UNSPECIFIED");
            };
            use CertificateError as Why;
            match why {
                Why::Other(other) if other.to_string() == "CaUsedAsEndEntity" => {
                    if !own {
                        return Err(if leaf.signed_itself() {
                            "DEPTH_ZERO_SELF_SIGNED_CERT"
                        } else {
                            "CA_CERTIFICATE_AS_LEAF"
                        });
                    }
                    // The library stops here, before it looks at the rest of the certificate.
                    leaf.nothing_unknown()?;
                }
                Why::UnknownIssuer => return Err(self.no_root(&leaf, &sent, now)),
                Why::Expired | Why::ExpiredContext { .. } => return Err("CERT_HAS_EXPIRED"),
                Why::NotValidYet | Why::NotValidYetContext { .. } => return Err("CERT_NOT_YET_VALID"),
                Why::NotValidForName | Why::NotValidForNameContext { .. } => {
                    return Err("ERR_TLS_CERT_ALTNAME_INVALID");
                }
                Why::InvalidPurpose | Why::InvalidPurposeContext { .. } => return Err("INVALID_PURPOSE"),
                Why::BadSignature => return Err("CERT_SIGNATURE_FAILURE"),
                _ => {
                    // The library says no more than that; the walk may know why.
                    walk()?;
                    return Err("UNSPECIFIED");
                }
            }
        }
        leaf.may_serve()?;
        if !own {
            walk()?;
        }
        let (dns, ips) = leaf.names()?;
        let dns: Vec<&str> = dns.iter().map(String::as_str).collect();
        if !name::accepts(&self.host, &dns, &ips) {
            return Err("ERR_TLS_CERT_ALTNAME_INVALID");
        }
        Ok(())
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        match self.judge(cert, intermediates, server_name, ocsp, now) {
            Ok(()) => Ok(ServerCertVerified::assertion()),
            Err(code) => Err(Error::General(code.to_owned())),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(message, cert, signed, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, signed, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// No check of the chain or of the name, as `rejectUnauthorized: false` of Node: for the relay of a target without TLS
/// checks. The signatures of the handshake are checked.
#[derive(Debug)]
pub(super) struct Unchecked(pub(super) Arc<CryptoProvider>);

/// The public key of a certificate, read past every other field of it, whatever they hold: `rejectUnauthorized: false`
/// of Node takes each certificate that OpenSSL reads, such as one of version 1 or with an unknown critical extension.
fn public_key(cert: &[u8]) -> Option<SubjectPublicKeyInfoRef<'_>> {
    let cert = AnyRef::from_der(cert).ok()?;
    let tbs = AnyRef::decode(&mut SliceReader::new(cert.value()).ok()?).ok()?;
    let mut fields = SliceReader::new(tbs.value()).ok()?;
    // The serial number, after the version, which version 1 leaves out; then the algorithm of the signature, the
    // issuer, the dates and the subject.
    if AnyRef::decode(&mut fields).ok()?.tag().is_context_specific() {
        AnyRef::decode(&mut fields).ok()?;
    }
    for _ in 0..4 {
        AnyRef::decode(&mut fields).ok()?;
    }
    SubjectPublicKeyInfoRef::decode(&mut fields).ok()
}

const RSA: &str = "1.2.840.113549.1.1.1";
const ELLIPTIC: &str = "1.2.840.10045.2.1";
const ED25519: &str = "1.3.101.112";
const P256: &str = "1.2.840.10045.3.1.7";
const P384: &str = "1.3.132.0.34";
const P521: &str = "1.3.132.0.35";

/// The check of a signature of `scheme` with a key of this kind, or `None` for a pair that is left to the TLS library.
/// An RSA key under 2048 bits is checked with PKCS#1 v1.5 alone.
fn algorithm(
    scheme: SignatureScheme,
    key: &str,
    curve: Option<&str>,
    tls13: bool,
) -> Option<&'static dyn VerificationAlgorithm> {
    use SignatureScheme as Scheme;
    use aws_lc_rs::signature as aws;
    Some(match (key, scheme) {
        (RSA, Scheme::RSA_PSS_SHA256) => &aws::RSA_PSS_2048_8192_SHA256,
        (RSA, Scheme::RSA_PSS_SHA384) => &aws::RSA_PSS_2048_8192_SHA384,
        (RSA, Scheme::RSA_PSS_SHA512) => &aws::RSA_PSS_2048_8192_SHA512,
        (RSA, Scheme::RSA_PKCS1_SHA256) if !tls13 => &aws::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
        (RSA, Scheme::RSA_PKCS1_SHA384) if !tls13 => &aws::RSA_PKCS1_2048_8192_SHA384,
        (RSA, Scheme::RSA_PKCS1_SHA512) if !tls13 => &aws::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
        (ED25519, Scheme::ED25519) => &aws::ED25519,
        // In TLS 1.2 a scheme names the hash alone, in TLS 1.3 the curve too.
        (ELLIPTIC, Scheme::ECDSA_NISTP256_SHA256) => match curve? {
            P256 => &aws::ECDSA_P256_SHA256_ASN1,
            P384 if !tls13 => &aws::ECDSA_P384_SHA256_ASN1,
            P521 if !tls13 => &aws::ECDSA_P521_SHA256_ASN1,
            _ => return None,
        },
        (ELLIPTIC, Scheme::ECDSA_NISTP384_SHA384) => match curve? {
            P384 => &aws::ECDSA_P384_SHA384_ASN1,
            P256 if !tls13 => &aws::ECDSA_P256_SHA384_ASN1,
            P521 if !tls13 => &aws::ECDSA_P521_SHA384_ASN1,
            _ => return None,
        },
        (ELLIPTIC, Scheme::ECDSA_NISTP521_SHA512) => match curve? {
            P521 => &aws::ECDSA_P521_SHA512_ASN1,
            P256 if !tls13 => &aws::ECDSA_P256_SHA512_ASN1,
            P384 if !tls13 => &aws::ECDSA_P384_SHA512_ASN1,
            _ => return None,
        },
        _ => return None,
    })
}

/// The signature of a handshake against the bare key of the certificate, or `None` when the key or the scheme is one
/// that is left to the TLS library.
fn signed_by_key(
    message: &[u8],
    cert: &CertificateDer<'_>,
    signed: &DigitallySignedStruct,
    tls13: bool,
) -> Option<Result<HandshakeSignatureValid, Error>> {
    let info = public_key(cert)?;
    let key = info.algorithm.oid.to_string();
    let curve = info
        .algorithm
        .parameters
        .and_then(|p| p.decode_as::<ObjectIdentifier>().ok());
    let curve = curve.map(|curve| curve.to_string());
    let algorithm = algorithm(signed.scheme, &key, curve.as_deref(), tls13)?;
    let public = UnparsedPublicKey::new(algorithm, info.subject_public_key.as_bytes()?);
    Some(match public.verify(message, signed.signature()) {
        Ok(()) => Ok(HandshakeSignatureValid::assertion()),
        Err(_) => Err(Error::InvalidCertificate(CertificateError::BadSignature)),
    })
}

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        signed_by_key(message, cert, signed, false).unwrap_or_else(|| {
            rustls::crypto::verify_tls12_signature(message, cert, signed, &self.0.signature_verification_algorithms)
        })
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        signed_by_key(message, cert, signed, true).unwrap_or_else(|| {
            rustls::crypto::verify_tls13_signature(message, cert, signed, &self.0.signature_verification_algorithms)
        })
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The codes that `judge` gives, to find them again in the error of a handshake.
pub(super) const CODES: [&str; 13] = [
    "UNSPECIFIED",
    "INVALID_PURPOSE",
    "PATH_LENGTH_EXCEEDED",
    "CERT_HAS_EXPIRED",
    "CERT_NOT_YET_VALID",
    "CA_CERTIFICATE_AS_LEAF",
    "CERT_SIGNATURE_FAILURE",
    "ERR_TLS_CERT_ALTNAME_INVALID",
    "DEPTH_ZERO_SELF_SIGNED_CERT",
    "SELF_SIGNED_CERT_IN_CHAIN",
    "UNABLE_TO_GET_ISSUER_CERT",
    "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
    "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
];
