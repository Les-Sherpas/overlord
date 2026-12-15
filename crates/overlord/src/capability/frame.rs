//! What both capability-URL frame routes (`/lavish/v/{cap}/…`, `/plugins/v/{cap}/…`) share: how a path segment or query
//! value is encoded, and how a list of response headers is set.

use axum::http::{HeaderName, HeaderValue};
use axum::response::Response;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// What a forwarded path segment or query value is encoded with: everything but ALPHA, DIGIT and `-._~`.
pub const STRICT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// `path` with each `/`-separated segment encoded with [`STRICT`], the `/` kept.
pub fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|part| utf8_percent_encode(part, STRICT).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Sets each of `headers` on `response`; a value that is not a valid header value is left out.
pub fn apply(response: &mut Response, headers: &[(&'static str, String)]) {
    for (name, value) in headers {
        if let Ok(value) = HeaderValue::from_str(value) {
            response
                .headers_mut()
                .insert(HeaderName::from_static(name), value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::encode_path;

    #[test]
    fn encode_path_encodes_each_segment_and_keeps_the_slashes() {
        assert_eq!(encode_path("a b/c%d/~e-f_g.h"), "a%20b/c%25d/~e-f_g.h");
        assert_eq!(encode_path("x?y#z/"), "x%3Fy%23z/");
    }
}
