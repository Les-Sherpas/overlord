//! An egress call as its caller sends it ([`EgressFetchBody`]) and as overlordd answers it ([`EgressFetchAnswer`]), and
//! the checks that turn the one into a request overlordd may send ([`checked`]).

use std::collections::BTreeMap;
use std::net::IpAddr;

use overlord_core::Error;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::secret::SecretRef;

/// The methods a caller may send.
pub const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
/// The most headers a caller may send.
pub const HEADERS_MAX: usize = 32;
/// Headers overlordd sets or that would steer the connection itself: a caller never sends them.
const REFUSED_HEADERS: [&str; 11] = [
    "host",
    "cookie",
    "content-length",
    "connection",
    "transfer-encoding",
    "te",
    "upgrade",
    "keep-alive",
    "trailer",
    "proxy-authorization",
    "proxy-connection",
];

/// One HTTPS request a lens or a plugin asks overlordd to make.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EgressFetchBody {
    /// The absolute `https://` URL: any public host.
    #[schema(min_length = 1)]
    pub url: String,
    /// `GET` (the default), `HEAD`, `POST`, `PUT`, `PATCH` or `DELETE`.
    #[serde(default)]
    #[schema(nullable = false)]
    pub method: Option<String>,
    /// The request's headers by name; `Host`, `Cookie` and the connection's own are refused.
    #[serde(default)]
    #[schema(nullable = false)]
    pub headers: Option<BTreeMap<String, String>>,
    /// The body as text (JSON goes as a string with its `content-type`); none for `GET` and `HEAD`.
    #[serde(default)]
    #[schema(nullable = false)]
    pub body: Option<String>,
    /// The secret overlordd injects: the caller never holds its value.
    #[serde(default)]
    #[schema(nullable = false)]
    pub secret: Option<EgressSecretUse>,
}

/// A secret by reference, and where overlordd puts its value in the request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EgressSecretUse {
    /// `op://<vault>/<item>/<field>`, `bw://<item id>/<field>`, or `secret:perso/NAME` / `secret:work/NAME`.
    #[serde(rename = "ref")]
    #[schema(rename = "ref", min_length = 1)]
    pub reference: String,
    /// The header that carries it; give `header` or `query`, not both.
    #[serde(default)]
    #[schema(nullable = false)]
    pub header: Option<String>,
    /// The query parameter that carries it.
    #[serde(default)]
    #[schema(nullable = false)]
    pub query: Option<String>,
    /// Written before the value, such as `Bearer `.
    #[serde(default)]
    #[schema(nullable = false)]
    pub prefix: Option<String>,
}

/// What the external host answered.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EgressFetchAnswer {
    /// Its HTTP status.
    pub status: u16,
    /// Its headers, names lower-cased; `set-cookie` dropped.
    pub headers: BTreeMap<String, String>,
    /// Its body as text (invalid UTF-8 replaced), the secret's value masked as `[secret]`.
    pub body: String,
}

/// Where a secret goes in the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Header(String),
    Query(String),
}

impl Placement {
    /// `header <name>` or `query <name>`: as the approval card and the access list show it.
    pub fn shown(&self) -> String {
        match self {
            Placement::Header(name) => format!("header {name}"),
            Placement::Query(name) => format!("query {name}"),
        }
    }
}

/// The secret of a checked request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretUse {
    pub reference: SecretRef,
    pub placement: Placement,
    pub prefix: String,
}

/// A request overlordd may send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub url: url::Url,
    /// The URL's host, lower-cased: what the owner's calls are counted and its consents bound by.
    pub host: String,
    pub method: &'static str,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub secret: Option<SecretUse>,
}

/// Why `url` may not be called, or its host: an `https://` URL with no user info, to a host that is no loopback,
/// private, link-local or unspecified address and no `localhost`.
pub fn host_problem(url: &url::Url) -> Result<String, String> {
    if url.scheme() != "https" {
        return Err(format!("{}: only https:// URLs are fetched", url.scheme()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("the URL carries a user or a password: send it as a secret".to_owned());
    }
    let host = match url.host() {
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            if name == "localhost" || name.ends_with(".localhost") {
                return Err(format!(
                    "{name} is this machine: only public hosts are fetched"
                ));
            }
            name
        }
        Some(url::Host::Ipv4(ip)) => {
            blocked_ip(IpAddr::V4(ip))?;
            ip.to_string()
        }
        Some(url::Host::Ipv6(ip)) => {
            blocked_ip(IpAddr::V6(ip))?;
            ip.to_string()
        }
        None => return Err("the URL names no host".to_owned()),
    };
    Ok(host)
}

/// Refused: an address of this machine or of its private network.
pub fn blocked_ip(ip: IpAddr) -> Result<(), String> {
    let blocked = match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| blocked_ip(IpAddr::V4(v4)).is_err())
        }
    };
    if blocked {
        Err(format!(
            "{ip} is a loopback, private or link-local address: only public hosts are fetched"
        ))
    } else {
        Ok(())
    }
}

/// `body` as overlordd sends it, or why not (a refusal naming the field and the fix).
pub fn checked(body: EgressFetchBody) -> Result<Checked, Error> {
    let url = url::Url::parse(body.url.trim())
        .map_err(|e| Error::refused(format!("`url` {}: {e}", body.url)))?;
    let host = host_problem(&url).map_err(|why| Error::refused(format!("`url`: {why}")))?;
    let asked = body.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
    let method = METHODS.into_iter().find(|m| *m == asked).ok_or_else(|| {
        Error::refused(format!("`method` {asked}: one of {}", METHODS.join(", ")))
    })?;
    if body.body.is_some() && matches!(method, "GET" | "HEAD") {
        return Err(Error::refused(format!(
            "a {method} sends no `body`: use POST, PUT or PATCH"
        )));
    }
    let headers = body.headers.unwrap_or_default();
    if headers.len() > HEADERS_MAX {
        return Err(Error::refused(format!(
            "{} headers: send at most {HEADERS_MAX}",
            headers.len()
        )));
    }
    let mut sent = Vec::with_capacity(headers.len() + 1);
    for (name, value) in headers {
        header_problem(&name, &value).map_err(Error::refused)?;
        sent.push((name.to_ascii_lowercase(), value));
    }
    let secret = body.secret.map(|s| secret_use(s, &sent)).transpose()?;
    Ok(Checked {
        url,
        host,
        method,
        headers: sent,
        body: body.body.map(String::into_bytes),
        secret,
    })
}

fn header_problem(name: &str, value: &str) -> Result<(), String> {
    if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err() {
        return Err(format!("header `{name}` is no header name"));
    }
    let lower = name.to_ascii_lowercase();
    if REFUSED_HEADERS.contains(&lower.as_str()) || lower.starts_with("proxy-") {
        return Err(format!("header `{name}` is overlordd's to set: drop it"));
    }
    if reqwest::header::HeaderValue::from_str(value).is_err() {
        return Err(format!(
            "header `{name}`'s value holds a line break or a control character"
        ));
    }
    Ok(())
}

fn secret_use(secret: EgressSecretUse, headers: &[(String, String)]) -> Result<SecretUse, Error> {
    let reference = SecretRef::parse(&secret.reference).map_err(Error::refused)?;
    let placement = match (secret.header, secret.query) {
        (Some(header), None) => {
            header_problem(&header, "")
                .map_err(|why| Error::refused(format!("`secret.header`: {why}")))?;
            let lower = header.to_ascii_lowercase();
            if headers.iter().any(|(name, _)| *name == lower) {
                return Err(Error::refused(format!(
                    "header `{header}` is both sent and the secret's: drop it from `headers`"
                )));
            }
            Placement::Header(lower)
        }
        (None, Some(query)) if !query.trim().is_empty() => Placement::Query(query),
        _ => {
            return Err(Error::refused(
                "`secret` names where its value goes: `header` (such as `Authorization`) or `query`, one of them",
            ));
        }
    };
    let prefix = secret.prefix.unwrap_or_default();
    if prefix.chars().any(char::is_control) {
        return Err(Error::refused("`secret.prefix` holds a control character"));
    }
    Ok(SecretUse {
        reference,
        placement,
        prefix,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{EgressFetchBody, EgressSecretUse, Placement, checked};

    fn body(url: &str) -> EgressFetchBody {
        EgressFetchBody {
            url: url.to_owned(),
            method: None,
            headers: None,
            body: None,
            secret: None,
        }
    }

    fn refusal(b: EgressFetchBody) -> String {
        checked(b).unwrap_err().message().to_owned()
    }

    #[test]
    fn any_public_https_host_passes_and_this_machine_or_its_network_does_not() {
        let ok = checked(body("https://API.Example.com/v1?q=1")).unwrap();
        assert_eq!(ok.host, "api.example.com");
        assert_eq!(ok.method, "GET");
        for bad in [
            "http://api.example.com/",
            "https://localhost/",
            "https://a.localhost/",
            "https://127.0.0.1/",
            "https://10.0.0.8/",
            "https://192.168.1.1/",
            "https://169.254.169.254/",
            "https://[::1]/",
            "https://[fd00::1]/",
            "https://[::ffff:127.0.0.1]/",
            "https://user:pw@api.example.com/",
            "ftp://api.example.com/",
        ] {
            assert!(checked(body(bad)).is_err(), "{bad} must be refused");
        }
        assert!(
            checked(body("https://100.101.102.103/")).is_ok(),
            "a tailnet address is no private range"
        );
    }

    #[test]
    fn the_method_headers_and_body_are_held_to_what_a_request_may_carry() {
        assert!(
            refusal(EgressFetchBody {
                method: Some("TRACE".into()),
                ..body("https://a.example/")
            })
            .contains("TRACE")
        );
        assert!(
            refusal(EgressFetchBody {
                body: Some("x".into()),
                ..body("https://a.example/")
            })
            .contains("no `body`")
        );
        for name in ["Host", "Cookie", "Proxy-Authorization", "Transfer-Encoding"] {
            let headers = Some([(name.to_owned(), "x".to_owned())].into());
            assert!(
                refusal(EgressFetchBody {
                    headers,
                    ..body("https://a.example/")
                })
                .contains(name),
                "{name}"
            );
        }
        let headers = Some([("X-A".to_owned(), "a\r\nb".to_owned())].into());
        assert!(
            refusal(EgressFetchBody {
                headers,
                ..body("https://a.example/")
            })
            .contains("line break")
        );
        let post = checked(EgressFetchBody {
            method: Some("post".into()),
            body: Some("{}".into()),
            ..body("https://a.example/")
        })
        .unwrap();
        assert_eq!((post.method, post.body), ("POST", Some(b"{}".to_vec())));
    }

    #[test]
    fn a_secret_names_one_place_and_a_known_ref() {
        let with = |header: Option<&str>, query: Option<&str>, reference: &str| EgressFetchBody {
            secret: Some(EgressSecretUse {
                reference: reference.to_owned(),
                header: header.map(str::to_owned),
                query: query.map(str::to_owned),
                prefix: Some("Bearer ".into()),
            }),
            ..body("https://a.example/")
        };
        let ok = checked(with(Some("Authorization"), None, "secret:perso/API_KEY")).unwrap();
        assert_eq!(
            ok.secret.unwrap().placement,
            Placement::Header("authorization".into())
        );
        let ok = checked(with(None, Some("appid"), "op://Private/Weather/credential")).unwrap();
        assert_eq!(
            ok.secret.unwrap().placement,
            Placement::Query("appid".into())
        );
        assert!(refusal(with(None, None, "secret:perso/K")).contains("`header`"));
        assert!(refusal(with(Some("a"), Some("b"), "secret:perso/K")).contains("`header`"));
        assert!(checked(with(Some("x-key"), None, "env:HOME")).is_err());
        let both = EgressFetchBody {
            headers: Some([("X-Key".to_owned(), "mine".to_owned())].into()),
            ..with(Some("x-key"), None, "secret:perso/K")
        };
        assert!(refusal(both).contains("both sent"));
    }
}
