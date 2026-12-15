//! The routes' typed extractors: a JSON body, the query and the path decoded into the types the document declares
//! ([`super::schema`]), every misfit a 400 `{error}` in serde's words, a body over its route's cap a 413. The checks
//! serde has no attribute for (a length, a count, a range, a pattern) are the `deserialize_with` functions below,
//! named beside the `#[schema]` bound they enforce.

use std::sync::LazyLock;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use regex::Regex;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};

use super::gate::BodyCap;
use super::http::ApiError;

/// A JSON body decoded into `T`. An empty body reads as `{}`; unknown keys are dropped unless `T` denies them.
#[derive(Debug, Clone)]
pub struct Json<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Json<T>, ApiError> {
        decode(&body_bytes(req, state).await?).map(Json)
    }
}

/// A JSON body as [`Json`] decodes it.
pub fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    let text: &[u8] = if body.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        body
    };
    let mut json = serde_json::Deserializer::from_slice(text);
    serde_path_to_error::deserialize(&mut json).map_err(|e| {
        let at = e.path().to_string();
        let e = e.into_inner();
        if e.is_syntax() || e.is_eof() {
            ApiError::http(StatusCode::BAD_REQUEST, "Malformed JSON in request body")
        } else if at == "." {
            ApiError::Invalid(e.to_string())
        } else {
            ApiError::Invalid(format!("{at}: {e}"))
        }
    })
}

/// The body's bytes within its route's cap ([`BodyCap`]): over it, the cap's 413.
pub async fn body_bytes<S: Send + Sync>(req: Request, state: &S) -> Result<Bytes, ApiError> {
    let too_large = req
        .extensions()
        .get::<BodyCap>()
        .map(|cap| cap.too_large.clone());
    Bytes::from_request(req, state)
        .await
        .map_err(|e: BytesRejection| match e.status() {
            StatusCode::PAYLOAD_TOO_LARGE => ApiError::http(
                StatusCode::PAYLOAD_TOO_LARGE,
                too_large.unwrap_or_else(|| e.body_text()),
            ),
            status => ApiError::http(status, e.body_text()),
        })
}

/// A query's pairs, decoded, each key's first value alone (as `URLSearchParams.get` reads it).
pub fn first_pairs(query: Option<&str>) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(query.unwrap_or_default()).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    pairs.retain(|(k, _)| seen.insert(k.clone()));
    pairs
}

/// The query decoded into `T`, a repeated key read as its first value.
#[derive(Debug, Clone)]
pub struct Query<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Query<T>, ApiError>> + Send {
        let pairs = first_pairs(parts.uri.query());
        std::future::ready(
            serde_urlencoded::to_string(&pairs)
                .map_err(|e| ApiError::Invalid(e.to_string()))
                .and_then(|query| {
                    serde_urlencoded::from_str(&query)
                        .map(Query)
                        .map_err(|e| ApiError::Invalid(format!("the query does not fit: {e}")))
                }),
        )
    }
}

/// The path parameters decoded into `T`.
#[derive(Debug, Clone)]
pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Path<T>, ApiError> {
        axum::extract::Path::<T>::from_request_parts(parts, state)
            .await
            .map(|p| Path(p.0))
            .map_err(|e| ApiError::Invalid(e.body_text()))
    }
}

// ── the checks serde has no attribute for ─────────────────────────────────────────────────────────────────────────

/// `text`'s length as JavaScript's `.length` counts it, in UTF-16 units: the web's own checks (zod) count the same
/// way, so a text one side takes the other never refuses.
fn length<E: serde::de::Error>(text: &str, min: usize, max: usize) -> Result<(), E> {
    let n = text.encode_utf16().count();
    if n < min {
        return Err(E::custom(format!(
            "too short: expected at least {min} character(s), got {n}"
        )));
    }
    if n > max {
        return Err(E::custom(format!(
            "too long: expected at most {max} character(s), got {n}"
        )));
    }
    Ok(())
}

/// A string of `MIN..=MAX` UTF-16 units (`minLength`, `maxLength`).
pub fn text<'de, D: Deserializer<'de>, const MIN: usize, const MAX: usize>(
    d: D,
) -> Result<String, D::Error> {
    let text = String::deserialize(d)?;
    length(&text, MIN, MAX)?;
    Ok(text)
}

/// An optional field that is not nullable: absent reads `None` (with `#[serde(default)]`, which skips this), present
/// must be a `T`, so an explicit `null` is refused as the document says.
pub fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// An absent string, or one of `MIN..=MAX` UTF-16 units; `null` is refused.
pub fn opt_text<'de, D: Deserializer<'de>, const MIN: usize, const MAX: usize>(
    d: D,
) -> Result<Option<String>, D::Error> {
    let text = String::deserialize(d)?;
    length(&text, MIN, MAX)?;
    Ok(Some(text))
}

fn count<E: serde::de::Error>(n: usize, min: usize, max: usize) -> Result<(), E> {
    if n < min || n > max {
        let most = if max == usize::MAX {
            String::new()
        } else {
            format!(" and at most {max}")
        };
        return Err(E::custom(format!(
            "expected at least {min}{most} item(s), got {n}"
        )));
    }
    Ok(())
}

/// A list of `MIN..=MAX` items (`minItems`, `maxItems`).
pub fn items<'de, D: Deserializer<'de>, T: Deserialize<'de>, const MIN: usize, const MAX: usize>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let items = Vec::<T>::deserialize(d)?;
    count(items.len(), MIN, MAX)?;
    Ok(items)
}

/// An absent list, or one of `MIN..=MAX` items; `null` is refused.
pub fn opt_items<
    'de,
    D: Deserializer<'de>,
    T: Deserialize<'de>,
    const MIN: usize,
    const MAX: usize,
>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    let items = Vec::<T>::deserialize(d)?;
    count(items.len(), MIN, MAX)?;
    Ok(Some(items))
}

/// A list of `MIN..=MAX` strings, each of `LEN_MIN..=LEN_MAX` characters.
pub fn texts<
    'de,
    D: Deserializer<'de>,
    const MIN: usize,
    const MAX: usize,
    const LEN_MIN: usize,
    const LEN_MAX: usize,
>(
    d: D,
) -> Result<Vec<String>, D::Error> {
    let items = Vec::<String>::deserialize(d)?;
    count(items.len(), MIN, MAX)?;
    for item in &items {
        length(item, LEN_MIN, LEN_MAX)?;
    }
    Ok(items)
}

/// A JSON number that is an integer, as JavaScript's `Number.isInteger` reads one (`5.0` is `5`), within
/// `MIN..=MAX`.
fn integer<E: serde::de::Error, const MIN: i64, const MAX: i64>(n: f64) -> Result<i64, E> {
    if !n.is_finite() || n.fract() != 0.0 {
        return Err(E::custom(format!("expected an integer, got {n}")));
    }
    // An integer value within `i64`'s range reads exactly as its decimal digits.
    let int = format!("{n:.0}")
        .parse::<i64>()
        .map_err(|_| E::custom(format!("out of range: expected {MIN} to {MAX}, got {n}")))?;
    if int < MIN || int > MAX {
        return Err(E::custom(format!(
            "out of range: expected {MIN} to {MAX}, got {int}"
        )));
    }
    Ok(int)
}

/// An integer of `MIN..=MAX` (`minimum`/`exclusiveMinimum`, `maximum`).
pub fn int<'de, D: Deserializer<'de>, const MIN: i64, const MAX: i64>(
    d: D,
) -> Result<i64, D::Error> {
    integer::<_, MIN, MAX>(f64::deserialize(d)?)
}

/// An absent or null integer, or one of `MIN..=MAX`.
pub fn opt_int<'de, D: Deserializer<'de>, const MIN: i64, const MAX: i64>(
    d: D,
) -> Result<Option<i64>, D::Error> {
    Option::<f64>::deserialize(d)?
        .map(integer::<_, MIN, MAX>)
        .transpose()
}

/// A string `re` matches, refused in `what`'s words.
fn matching<'de, D: Deserializer<'de>>(
    d: D,
    re: &LazyLock<Option<Regex>>,
    what: &str,
) -> Result<String, D::Error> {
    let text = String::deserialize(d)?;
    if re.as_ref().is_some_and(|re| re.is_match(&text)) {
        Ok(text)
    } else {
        Err(D::Error::custom(what))
    }
}

/// The pattern of a GitHub repository, `owner/name`.
pub const REPO: &str = r"^[^/\s]+\/[^/\s]+$";
/// The pattern of a process id.
pub const PROCESS_ID: &str = r"^[A-Za-z0-9._-]{1,128}$";
/// The pattern of a release version.
pub const VERSION: &str = r"^[0-9]+\.[0-9]+\.[0-9]+$";
/// The pattern of an absolute path.
pub const ABSOLUTE: &str = r"^\/\S+$";

static REPO_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(REPO).ok());
static PROCESS_ID_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(PROCESS_ID).ok());
static VERSION_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(VERSION).ok());
static ABSOLUTE_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(ABSOLUTE).ok());

/// [`REPO`].
pub fn repo<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    matching(d, &REPO_RE, "repo is owner/name")
}

/// [`PROCESS_ID`].
pub fn process_id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    matching(d, &PROCESS_ID_RE, "a process id")
}

/// [`VERSION`].
pub fn version<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    matching(d, &VERSION_RE, "target is a release version (X.Y.Z)")
}

/// [`ABSOLUTE`].
pub fn absolute<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    matching(d, &ABSOLUTE_RE, "an absolute path")
}

/// No upper bound on a length or a count.
pub const ANY: usize = usize::MAX;
/// No upper bound on an integer.
pub const INT_MAX: i64 = i64::MAX;

/// A body as sent, within its route's cap: a route that parses it in its own words (a JSON-RPC message, a Google
/// sign-in's pasted callback).
#[derive(Debug, Clone)]
pub struct RawBody(pub Bytes);

impl<S: Send + Sync> FromRequest<S> for RawBody {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<RawBody, ApiError> {
        body_bytes(req, state).await.map(RawBody)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde::Deserialize;

    use super::text;

    #[derive(Debug, Deserialize)]
    struct Short {
        #[serde(deserialize_with = "text::<_, 1, 2>")]
        word: String,
    }

    #[test]
    fn a_length_counts_utf16_units_as_the_web_does() {
        // One emoji is two UTF-16 units (JavaScript's `.length` is 2): it fits a cap of 2, two of them do not.
        assert_eq!(
            serde_json::from_str::<Short>(r#"{"word":"😀"}"#)
                .unwrap()
                .word,
            "😀"
        );
        assert!(serde_json::from_str::<Short>(r#"{"word":"😀😀"}"#).is_err());
        assert!(serde_json::from_str::<Short>(r#"{"word":"é😀"}"#).is_err());
    }

    #[test]
    fn a_repeated_query_key_reads_as_its_first_value() {
        assert_eq!(
            super::first_pairs(Some("project=a&project=b&q=x+y%21")),
            vec![
                ("project".to_owned(), "a".to_owned()),
                ("q".to_owned(), "x y!".to_owned())
            ]
        );
    }

    #[derive(Debug, Deserialize)]
    struct Sized {
        #[serde(deserialize_with = "super::int::<_, 1, 20>")]
        size: i64,
        #[serde(default, deserialize_with = "super::opt_text::<_, 1, 9>")]
        name: Option<String>,
    }

    #[test]
    fn an_integer_may_be_written_as_a_whole_float_and_an_optional_text_is_never_null() {
        assert_eq!(
            serde_json::from_str::<Sized>(r#"{"size":5.0}"#)
                .unwrap()
                .size,
            5
        );
        assert!(serde_json::from_str::<Sized>(r#"{"size":5.5}"#).is_err());
        assert!(serde_json::from_str::<Sized>(r#"{"size":21}"#).is_err());
        assert_eq!(
            serde_json::from_str::<Sized>(r#"{"size":1}"#).unwrap().name,
            None
        );
        assert!(serde_json::from_str::<Sized>(r#"{"size":1,"name":null}"#).is_err());
    }
}
