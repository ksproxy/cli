use super::*;
use crate::answers::{self, undefined};
use serde_json::Value;

#[test]
fn reach_reason_answers_as_node() {
    answers::check("kinds.engines.http", "reachReason", |a| {
        let code = a[0]["cause"]["code"].as_str().or_else(|| a[0]["code"].as_str());
        Ok(code.and_then(reach_reason).map_or_else(undefined, Value::from))
    });
}

// test/http-transport.test.js and the list of src/kinds/engines/http.js
#[test]
fn each_code_of_the_list_has_its_fixed_reason_and_no_other_code_has_one() {
    let untrusted =
        "the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)";
    for (codes, reason) in [
        (
            &[
                "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
                "SELF_SIGNED_CERT_IN_CHAIN",
                "DEPTH_ZERO_SELF_SIGNED_CERT",
                "UNABLE_TO_GET_ISSUER_CERT",
                "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
                "CERT_UNTRUSTED",
            ][..],
            untrusted,
        ),
        (
            &["CERT_HAS_EXPIRED", "CERT_NOT_YET_VALID"],
            "the server's certificate has expired or is not valid yet",
        ),
        (
            &["ERR_TLS_CERT_ALTNAME_INVALID", "HOSTNAME_MISMATCH"],
            "the server's certificate is for another host name",
        ),
        (&["ECONNREFUSED"], "the connection was refused"),
        (&["ENOTFOUND", "EAI_AGAIN"], "the host name was not found"),
        (&["ETIMEDOUT", "UND_ERR_CONNECT_TIMEOUT"], "the connection timed out"),
        (
            &["ECONNRESET", "UND_ERR_SOCKET"],
            "the connection was closed by the other side",
        ),
    ] {
        for code in codes {
            assert_eq!(reach_reason(code), Some(reason), "{code}");
        }
    }
    for code in ["", "EPIPE", "econnrefused"] {
        assert_eq!(reach_reason(code), None, "{code}");
    }
}
