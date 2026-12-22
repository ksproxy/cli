//! `reachReason` of src/kinds/engines/http.js: why a request got no reply, from a fixed list and chosen by the code of
//! the error only, never by its message, which may hold a header value. For the doctor checks and the MCP client.

/// The fixed reason for a code of a failed request, or `None` when the code is not in the list.
pub fn reach_reason(code: &str) -> Option<&'static str> {
    Some(match code {
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
        | "SELF_SIGNED_CERT_IN_CHAIN"
        | "DEPTH_ZERO_SELF_SIGNED_CERT"
        | "UNABLE_TO_GET_ISSUER_CERT"
        | "UNABLE_TO_GET_ISSUER_CERT_LOCALLY"
        | "CERT_UNTRUSTED" => {
            "the server's certificate is not trusted (set extraCaFiles, or NODE_EXTRA_CA_CERTS for start, to its CA)"
        }
        "CERT_HAS_EXPIRED" | "CERT_NOT_YET_VALID" => "the server's certificate has expired or is not valid yet",
        "ERR_TLS_CERT_ALTNAME_INVALID" | "HOSTNAME_MISMATCH" => "the server's certificate is for another host name",
        "ECONNREFUSED" => "the connection was refused",
        "ENOTFOUND" | "EAI_AGAIN" => "the host name was not found",
        "ETIMEDOUT" | "UND_ERR_CONNECT_TIMEOUT" => "the connection timed out",
        "ECONNRESET" | "UND_ERR_SOCKET" => "the connection was closed by the other side",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
