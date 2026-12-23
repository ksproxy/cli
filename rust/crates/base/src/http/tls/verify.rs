//! The check of a server's certificate. The TLS library does the work (signatures, dates, the chain to a root, the
//! name); this asks beside it what OpenSSL and Node ask and it does not: what each certificate of the chain may be used
//! for, who may sign, how long a chain may be, and the name as Node matches it. A certificate that signed itself and is
//! among the CAs given is taken as the server's own, as Node takes it.
//!
//! Every refusal is `Error::General` with the code that Node gives the failure, for `reach_reason` and the doctor check.

use crate::http::tls::name;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use std::net::IpAddr;
use std::sync::Arc;
use x509_cert::Certificate;
use x509_cert::der::oid::AssociatedOid;
use x509_cert::der::{Decode, Encode};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage, SubjectAltName};

const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";
const NETSCAPE_TYPE: &str = "2.16.840.1.113730.1.1";
/// The most certificates that a chain is followed through.
const MAX_DEPTH: usize = 10;

/// A certificate of the server, or a CA that was given, with what is asked of it.
#[derive(Debug)]
struct Known {
    der: CertificateDer<'static>,
    cert: Certificate,
    subject: Vec<u8>,
    issuer: Vec<u8>,
}

impl Known {
    fn read(der: &CertificateDer<'_>) -> Option<Known> {
        let cert = Certificate::from_der(der).ok()?;
        let subject = cert.tbs_certificate().subject().to_der().ok()?;
        let issuer = cert.tbs_certificate().issuer().to_der().ok()?;
        Some(Known {
            der: der.clone().into_owned(),
            cert,
            subject,
            issuer,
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

/// The name of a root of the built-in list, without the header of its DER form.
fn is_builtin(name: &[u8]) -> bool {
    let contents = match name {
        [0x30, length, rest @ ..] if *length < 0x80 => rest,
        [0x30, length, rest @ ..] => rest.get(usize::from(length & 0x7f)..).unwrap_or_default(),
        _ => return false,
    };
    webpki_roots::TLS_SERVER_ROOTS
        .iter()
        .any(|root| root.subject.as_ref() == contents)
}

#[derive(Debug)]
pub(super) struct Verifier {
    usual: Arc<WebPkiServerVerifier>,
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
        let mut roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let (anchors, others): (Vec<Known>, Vec<Known>) =
            given.iter().filter_map(Known::read).partition(Known::signed_itself);
        for anchor in anchors.iter().filter(|anchor| anchor.out_of_date(now).is_none()) {
            // One that the library cannot read is left out.
            roots.add(anchor.der.clone()).ok();
        }
        let usual = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .map_err(|error| Error::General(error.to_string()))?;
        Ok(Verifier {
            usual,
            host: host.to_owned(),
            anchors,
            others,
        })
    }

    /// Follows the names from the server's certificate to a root and asks of each CA on the way what it may do. The
    /// library has checked the signatures; a certificate that the server sends with the same name as one of the way
    /// is asked too.
    fn walk(&self, leaf: &Known, sent: &[Known], now: UnixTime) -> Result<(), &'static str> {
        let mut current = leaf;
        for below in 0..MAX_DEPTH {
            let issuer = &current.issuer;
            let mut anchors = self.anchors.iter().filter(|one| &one.subject == issuer).peekable();
            if anchors.peek().is_some() {
                let good = anchors
                    .clone()
                    .any(|one| one.out_of_date(now).is_none() && one.may_sign(below).is_ok());
                let first = anchors.next().map_or(Ok(()), |one| one.may_sign(below));
                return if good { Ok(()) } else { first };
            }
            if is_builtin(issuer) {
                return Ok(());
            }
            let mut next = None;
            for one in sent
                .iter()
                .chain(&self.others)
                .filter(|one| &one.subject == issuer && !one.signed_itself())
            {
                one.may_sign(below)?;
                next.get_or_insert(one);
            }
            match next {
                Some(one) => current = one,
                None => return Ok(()),
            }
        }
        Err("UNSPECIFIED")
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
        let mut all: Vec<CertificateDer<'_>> = intermediates.to_vec();
        all.extend(self.others.iter().map(|one| one.der.clone()));
        if let Err(error) = self.usual.verify_server_cert(cert, &all, server_name, ocsp, now) {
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
                    self.walk(&leaf, &sent, now)?;
                    return Err("UNSPECIFIED");
                }
            }
        }
        leaf.may_serve()?;
        if !own {
            self.walk(&leaf, &sent, now)?;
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
        self.usual.verify_tls12_signature(message, cert, signed)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.usual.verify_tls13_signature(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.usual.supported_verify_schemes()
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
