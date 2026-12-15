//! GitHub API writes, as an endpoint and a body classify them, and the HTTP clients (curl,
//! wget, httpie, xh) that send them.
//!
//! One change: TS's `decodeURIComponent` throws on a malformed form body (`branch=%zz`), which threw out of the whole
//! check; `classify` answers that with `Err(Stop::Probe)`, so the caller falls back as TS's did.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::guard::argv::{ValueOption, option_at, positionals};
use crate::guard::path::resolve;
use crate::guard::{Probe, ProbeError, Rule};
use crate::http::is_safe_method;

use super::context::{Check, Ctx, PROTECTED, Stop, compile, hit};
use super::git::github_slug;
use super::writes::outside_main;

/// Where a GitHub API call is classified: the host that answers branch questions, the directory the call runs in, and
/// whether the caller is held to the worker allowlist (a session outside the main one).
pub(crate) struct ApiScope<'s> {
    pub probe: &'s dyn Probe,
    pub cwd: &'s str,
    pub worker: bool,
}

impl<'s> ApiScope<'s> {
    /// The scope of a call made in `ctx`.
    pub(crate) fn of(ctx: &'s Ctx<'_>) -> ApiScope<'s> {
        ApiScope {
            probe: ctx.probe,
            cwd: &ctx.cwd,
            worker: outside_main(ctx.who),
        }
    }
}

/// The branches no GitHub API write may move: `main`, `master`, the default branch of the checkout's `origin` at
/// `cwd`, and, when `repo` (`owner/name`) is known, the branches GitHub protects in it and its default branch.
pub(crate) fn protected_set(
    probe: &dyn Probe,
    cwd: &str,
    repo: Option<&str>,
) -> Result<Vec<String>, ProbeError> {
    let mut set: Vec<String> = PROTECTED.iter().map(|b| (*b).to_owned()).collect();
    set.extend(probe.default_branch(cwd, "origin")?);
    if let Some(repo) = repo {
        set.extend(probe.protected_branches(cwd, repo)?);
    }
    set.retain(|b| !b.is_empty());
    set.sort();
    set.dedup();
    Ok(set)
}

/// The rule for a write whose body cannot be read, to an endpoint that merges or moves a ref; `None` for any other.
pub(crate) fn blind_write(endpoint: &str) -> Option<Rule> {
    let path = api_path(endpoint);
    if path == "graphql" || path.ends_with("/graphql") {
        return Some(Rule::GhApiGraphql);
    }
    if PULL_MERGE_PATH.is_match(&path) {
        return Some(Rule::GhApiMerge);
    }
    REFS_ANY_PATH.is_match(&path).then_some(Rule::GhApiRef)
}

pub(crate) static MERGE_MUTATION: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"(?-u:\b)(?:mergePullRequest|enablePullRequestAutoMerge|mergeBranch)(?-u:\b)")
});
static REF_MUTATION: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?-u:\b)(?:updateRefs?|createCommitOnBranch)(?-u:\b)"));

static API_HOST: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^(?:https?://[^/]+|api\.github\.com)"));
static PULL_MERGE_PATH: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^repos/[^/]+/[^/]+/(?:pulls/[^/]+/merge|merges)/?$"));

static HEAD_REF_PATH: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^repos/[^/]+/[^/]+/git/refs/heads/(.+?)/?$"));
static REFS_PATH: LazyLock<Regex> = LazyLock::new(|| compile(r"^repos/[^/]+/[^/]+/git/refs/?$"));
static REFS_ANY_PATH: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^repos/[^/]+/[^/]+/git/refs(?:/|$)"));
static CONTENTS_PATH: LazyLock<Regex> = LazyLock::new(|| compile(r"^repos/[^/]+/[^/]+/contents/"));
static BRANCH_FORM_FIELD: LazyLock<Regex> = LazyLock::new(|| compile("(?:^|&)branch=([^&]*)"));

/// `endpoint` as GitHub's API path: no scheme, host, `/api/v3`, leading slash or query.
pub fn api_path(endpoint: &str) -> String {
    let path = API_HOST.replace(endpoint, "");
    let path = path.strip_prefix("/api/v3").unwrap_or(&path);
    let path = path.strip_prefix('/').unwrap_or(path);
    path.find(['?', '#'])
        .map_or(path, |at| path.get(..at).unwrap_or(path))
        .to_owned()
}

/// Which GitHub API write `method` on `endpoint` with `body` (and gh's named `fields`) is, or `None` when it is none of
/// the guarded ones. For every caller: a merge (`gh-api-merge`, `gh-api-graphql`), and a write moving a branch of
/// `protected_set` (`gh-api-ref`, `gh-api-graphql`). For a worker (`scope.worker`), also any write outside the REST
/// allowlist (`worker_may_write`) or a GraphQL mutation outside `WORKER_MUTATIONS` (`gh-admin`).
pub(crate) fn classify(
    method: &str,
    endpoint: &str,
    body: &str,
    fields: &BTreeMap<String, String>,
    scope: &ApiScope<'_>,
) -> Result<Option<Rule>, Stop> {
    let raw = api_path(endpoint);
    if is_graphql(&raw) {
        return classify_graphql(body, fields, scope);
    }
    if is_safe_method(method) {
        return Ok(None);
    }
    let path = canonical_path(&raw);
    if is_graphql(&path) {
        return classify_graphql(body, fields, scope);
    }
    let readings = if path == raw {
        vec![path.as_str()]
    } else {
        vec![raw.as_str(), path.as_str()]
    };
    for reading in &readings {
        if PULL_MERGE_PATH.is_match(reading) {
            return Ok(Some(Rule::GhApiMerge));
        }
    }
    for reading in &readings {
        if let Some(rule) = ref_write(method, reading, body, fields, scope)? {
            return Ok(Some(rule));
        }
    }
    let plain = raw.strip_suffix('/').unwrap_or(&raw);
    let may = path == plain && worker_may_write(method, plain);
    Ok((scope.worker && !may).then_some(Rule::GhAdmin))
}

/// Whether an API path is GitHub's GraphQL endpoint.
fn is_graphql(path: &str) -> bool {
    path == "graphql" || path.ends_with("/graphql")
}

/// `path` as a server or client may route it: percent-escapes decoded (a malformed one kept as written), empty and
/// `.` segments dropped, a `..` segment removing the one before it (as curl squashes it).
fn canonical_path(path: &str) -> String {
    let decoded = decode_uri_component(path).unwrap_or_else(|_| path.to_owned());
    let mut segments: Vec<&str> = Vec::new();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            kept => segments.push(kept),
        }
    }
    segments.join("/")
}

/// The rule for a REST write (on a canonical `path`) that moves a branch of `protected_set`: a `git/refs/heads/{b}`
/// update or delete, a `git/refs` create whose body names `refs/heads/{b}`, a `contents` write to `{b}` or to the
/// default branch (no `branch` named). `None` for any other write.
fn ref_write(
    method: &str,
    path: &str,
    body: &str,
    fields: &BTreeMap<String, String>,
    scope: &ApiScope<'_>,
) -> Result<Option<Rule>, Stop> {
    let protected = || -> Result<Vec<String>, Stop> {
        let repo = rest_repo(path, scope)?;
        Ok(protected_set(scope.probe, scope.cwd, repo.as_deref())?)
    };
    if let Some(branch) = HEAD_REF_PATH.captures(path).and_then(|c| c.get(1)) {
        let branch = branch.as_str();
        return Ok(protected()?
            .iter()
            .any(|b| b == branch)
            .then_some(Rule::GhApiRef));
    }
    if REFS_PATH.is_match(path) {
        let texts = body_texts(body);
        let named = protected()?.iter().any(|b| {
            let full = format!("refs/heads/{b}");
            texts.iter().any(|t| names_whole(t, &full))
        });
        return Ok(named.then_some(Rule::GhApiRef));
    }
    if CONTENTS_PATH.is_match(path) && (method == "PUT" || method == "DELETE") {
        let branch = match fields.get("branch") {
            Some(branch) => Some(branch.clone()),
            None => json_branch(body)?,
        };
        let Some(branch) = branch else {
            return Ok(Some(Rule::GhApiRef));
        };
        return Ok(protected()?.contains(&branch).then_some(Rule::GhApiRef));
    }
    Ok(None)
}

/// TS `jsonField(body, "branch")`: the body's JSON `branch` string; a body that is no JSON is read as a form.
fn json_branch(body: &str) -> Result<Option<String>, Stop> {
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(serde_json::Value::Object(map)) => Ok(map
            .get("branch")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)),
        Ok(_) => Ok(None),
        Err(_) => match BRANCH_FORM_FIELD.captures(body).and_then(|c| c.get(1)) {
            Some(value) => decode_uri_component(value.as_str()).map(Some),
            None => Ok(None),
        },
    }
}

/// JS `decodeURIComponent`: every `%XX` decoded; a bad escape or bytes that are no UTF-8 throw (`URIError`).
fn decode_uri_component(text: &str) -> Result<String, Stop> {
    let malformed = || Stop::Probe(ProbeError("URIError: URI malformed".to_owned()));
    let mut out = String::with_capacity(text.len());
    let mut bytes: Vec<u8> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(escape) = rest.strip_prefix('%') {
            let hex = escape.get(..2).ok_or_else(malformed)?;
            let byte = u8::from_str_radix(hex, 16).map_err(|_| malformed())?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(malformed());
            }
            bytes.push(byte);
            rest = escape.get(2..).unwrap_or_default();
            continue;
        }
        if !bytes.is_empty() {
            out.push_str(&String::from_utf8(std::mem::take(&mut bytes)).map_err(|_| malformed())?);
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
        }
        rest = chars.as_str();
    }
    if !bytes.is_empty() {
        out.push_str(&String::from_utf8(bytes).map_err(|_| malformed())?);
    }
    Ok(out)
}

/// What one HTTP client's argv asks: its explicit method (`None`: the tool's default), body parts, URLs, named
/// fields.
#[derive(Debug, Default)]
struct HttpRequest {
    method: Option<String>,
    data: Vec<String>,
    urls: Vec<String>,
    fields: BTreeMap<String, String>,
}

/// A body value read: `@file` is the file's text.
type ReadData<'r> = &'r dyn Fn(&str) -> Result<String, Stop>;

/// What one of curl's value options does to the request (TS `CurlOption`'s function).
#[derive(Clone, Copy)]
enum CurlEffect {
    Method,
    Data,
    Upload,
    Url,
}

const CURL_OPTIONS: [(ValueOption, CurlEffect); 4] = [
    (
        ValueOption {
            long: &["--request"],
            short: &["-X"],
        },
        CurlEffect::Method,
    ),
    (
        ValueOption {
            long: &[
                "--data",
                "--data-raw",
                "--data-binary",
                "--data-ascii",
                "--data-urlencode",
                "--json",
                "--form",
                "--form-string",
            ],
            short: &["-d", "-F"],
        },
        CurlEffect::Data,
    ),
    (
        ValueOption {
            long: &["--upload-file"],
            short: &["-T"],
        },
        CurlEffect::Upload,
    ),
    (
        ValueOption {
            long: &["--url"],
            short: &[],
        },
        CurlEffect::Url,
    ),
];

const CURL_VALUES: &[&str] = &[
    "-H",
    "--header",
    "-o",
    "--output",
    "-u",
    "--user",
    "-A",
    "--user-agent",
    "-e",
    "--referer",
    "-b",
    "--cookie",
    "-c",
    "--cookie-jar",
    "-w",
    "--write-out",
    "-m",
    "--max-time",
    "--connect-timeout",
    "--retry",
    "-x",
    "--proxy",
    "--cacert",
    "--cert",
    "--key",
    "-E",
    "--resolve",
    "-r",
    "--range",
    "-K",
    "--config",
    "--max-redirs",
    "--limit-rate",
];
const WGET_DATA: &[&str] = &["--post-data", "--post-file", "--body-data", "--body-file"];
/// A data flag curl may add later: every `--data…`, `--json…` and `--form…` spelling with `=` is read as one.
static CURL_DATA_EQ: LazyLock<Regex> = LazyLock::new(|| compile("^--(?:data|json|form)[a-z-]*="));
static HTTP_METHOD: LazyLock<Regex> = LazyLock::new(|| compile("^[A-Z]+$"));
/// An httpie/xh request item: `k=v`, `k:=json`, `k==query` (not a body), `k@file`.
static HTTPIE_ITEM: LazyLock<Regex> = LazyLock::new(|| compile("(?s)^([^=:@]+)(:=|==|=|@)(.*)$"));
static GITHUB_API_URL: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?:^|//)api\.github\.com(?-u:\b)|/api/v3/|/api/graphql(?-u:\b)"));

/// The text after a word's first `=` (TS `a.slice(a.indexOf("=") + 1)` on a word known to hold one).
fn after_eq(a: &str) -> &str {
    a.split_once('=').map_or(a, |(_, value)| value)
}

/// Whether curl's option `flag`, spelled alone, takes the next word as its value.
fn curl_takes_value(flag: &str) -> bool {
    CURL_VALUES.contains(&flag)
        || CURL_OPTIONS
            .iter()
            .any(|(option, _)| option.short.contains(&flag) || option.long.contains(&flag))
}

/// curl's words with each short-option cluster split, as curl reads one: `-sX PUT` is `-s -X PUT`, and an option
/// that takes a value takes the rest of the cluster (`-sXPUT` is `-s -X PUT`), or the next word. A value is never
/// split.
fn curl_words(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut value_next = false;
    for a in args {
        if std::mem::take(&mut value_next) {
            out.push(a.clone());
            continue;
        }
        let Some(cluster) = a
            .strip_prefix('-')
            .filter(|c| c.chars().nth(1).is_some() && !c.starts_with('-'))
        else {
            value_next = curl_takes_value(a);
            out.push(a.clone());
            continue;
        };
        for (at, c) in cluster.char_indices() {
            let flag = format!("-{c}");
            let rest = cluster.get(at + c.len_utf8()..).unwrap_or_default();
            let takes = curl_takes_value(&flag);
            out.push(flag);
            if takes {
                if rest.is_empty() {
                    value_next = true;
                } else {
                    out.push(rest.to_owned());
                }
                break;
            }
        }
    }
    out
}

/// curl: its value options in every spelling (`-T` a PUT), `-G` (a GET whatever else says).
fn parse_curl(args: &[String], read_data: ReadData<'_>) -> Result<HttpRequest, Stop> {
    let args = &curl_words(args);
    let mut req = HttpRequest::default();
    let mut get = false;
    let mut i = 0;
    while let Some(a) = args.get(i) {
        let matched = CURL_OPTIONS
            .iter()
            .find_map(|(option, effect)| option_at(args, i, option).map(|found| (found, *effect)));
        if let Some((found, effect)) = matched {
            let value = found.value;
            match effect {
                CurlEffect::Method => req.method = value,
                CurlEffect::Data => req.data.push(read_data(value.as_deref().unwrap_or(""))?),
                CurlEffect::Upload => {
                    req.data
                        .push(read_data(&format!("@{}", value.as_deref().unwrap_or("")))?);
                    if req.method.is_none() {
                        req.method = Some("PUT".to_owned());
                    }
                }
                CurlEffect::Url => req.urls.push(value.unwrap_or_default()),
            }
            i = found.end;
        } else if CURL_DATA_EQ.is_match(a) {
            req.data.push(read_data(after_eq(a))?);
        } else if a == "-G" || a == "--get" {
            get = true;
        } else if CURL_VALUES.contains(&a.as_str()) {
            i += 1;
        } else if !a.starts_with('-') {
            req.urls.push(a.clone());
        }
        i += 1;
    }
    if get {
        req.method = Some("GET".to_owned());
    }
    Ok(req)
}

const WGET_VALUES: &[&str] = &[
    "-O",
    "-o",
    "-a",
    "-P",
    "--header",
    "-U",
    "--user",
    "--password",
    "-e",
];

/// wget: `--method`, the post/body data flags (`-file` ones read the file), `=` or a separate value.
fn parse_wget(args: &[String], read_data: ReadData<'_>) -> Result<HttpRequest, Stop> {
    let mut req = HttpRequest::default();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        let (flag, inline) = match a.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (a.as_str(), None),
        };
        let mut value = || {
            if let Some(value) = inline {
                return value.to_owned();
            }
            i += 1;
            args.get(i).cloned().unwrap_or_default()
        };
        if flag == "--method" {
            req.method = Some(value());
        } else if WGET_DATA.contains(&flag) {
            let v = value();
            req.data.push(if flag.ends_with("-file") {
                read_data(&format!("@{v}"))?
            } else {
                v
            });
        } else if WGET_VALUES.contains(&flag) {
            value();
        } else if !a.starts_with('-') {
            req.urls.push(a.clone());
        }
        i += 1;
    }
    Ok(req)
}

/// httpie and xh: [METHOD] URL [items]; `k=v` and `k:=json` items make a body.
fn parse_httpie(args: &[String], read_data: ReadData<'_>) -> Result<HttpRequest, Stop> {
    let mut req = HttpRequest::default();
    let pos = positionals(
        args,
        &[
            "-a",
            "--auth",
            "-A",
            "--auth-type",
            "--session",
            "-o",
            "--output",
        ],
    );
    let mut i = 0;
    if let Some(method) = pos.first().filter(|p| HTTP_METHOD.is_match(p)) {
        req.method = Some(method.clone());
        i = 1;
    }
    req.urls.push(pos.get(i).cloned().unwrap_or_default());
    for item in pos.iter().skip(i + 1) {
        let Some(m) = HTTPIE_ITEM.captures(item) else {
            continue;
        };
        let group = |n: usize| m.get(n).map_or("", |g| g.as_str());
        let op = group(2);
        if op == "==" {
            continue;
        }
        // `k@file` uploads the file, `k=@file` and `k:=@file` embed its text: the field is what the file holds.
        let from_file = op == "@" || group(3).starts_with('@');
        let value = if from_file {
            read_data(&format!("@{}", group(3).trim_start_matches('@')))?
        } else if op == ":=" {
            serde_json::from_str::<String>(group(3)).unwrap_or_else(|_| group(3).to_owned())
        } else {
            group(3).to_owned()
        };
        req.data.push(if from_file {
            value.clone()
        } else {
            item.clone()
        });
        req.fields.insert(group(1).to_owned(), value);
    }
    Ok(req)
}

/// An HTTP client's call to GitHub's API: a merge or a protected branch moved (`http-merge`), and for a worker any
/// write outside its allowlist (`gh-admin`), as `classify` reads it.
pub fn http(name: &str, args: &[String], ctx: &Ctx<'_>) -> Check {
    let read_data = |value: &str| -> Result<String, Stop> {
        match value.strip_prefix('@') {
            Some(file) => Ok(ctx
                .probe
                .read_file(&resolve(&ctx.cwd, file))?
                .unwrap_or_default()),
            None => Ok(value.to_owned()),
        }
    };
    let req = match name {
        "curl" => parse_curl(args, &read_data)?,
        "wget" => parse_wget(args, &read_data)?,
        _ => parse_httpie(args, &read_data)?,
    };
    let method = req
        .method
        .clone()
        .unwrap_or_else(|| if req.data.is_empty() { "GET" } else { "POST" }.to_owned());
    let body = req.data.join("\n");
    let scope = ApiScope::of(ctx);
    for url in &req.urls {
        if !GITHUB_API_URL.is_match(url) {
            continue;
        }
        let Some(rule) = classify(&method.to_uppercase(), url, &body, &req.fields, &scope)? else {
            continue;
        };
        let mut words = vec![name.to_owned()];
        words.extend(args.iter().cloned());
        let rule = if rule == Rule::GhAdmin {
            Rule::GhAdmin
        } else {
            Rule::HttpMerge
        };
        return Ok(Some(hit(rule, &words)));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{
        ApiScope, api_path, blind_write, classify, decode_uri_component, mutation_fields,
        worker_may_mutate,
    };
    use crate::guard::Rule;
    use crate::guard::rules::context::testing::Host;

    // Expected values computed from the TS functions this module was ported from.
    #[test]
    fn reads_an_endpoint_as_its_api_path() {
        assert_eq!(
            api_path("https://api.github.com/repos/o/r/pulls?x=1"),
            "repos/o/r/pulls"
        );
        assert_eq!(
            api_path("https://ghe.example.com/api/v3/repos/o/r/merges#x"),
            "repos/o/r/merges"
        );
        assert_eq!(api_path("api.github.com/graphql"), "graphql");
        assert_eq!(api_path("/repos/o/r"), "repos/o/r");
    }

    #[test]
    fn a_blind_write_to_a_merging_endpoint() {
        assert_eq!(
            blind_write("repos/o/r/pulls/5/merge"),
            Some(Rule::GhApiMerge)
        );
        assert_eq!(blind_write("repos/o/r/merges/"), Some(Rule::GhApiMerge));
        assert_eq!(blind_write("graphql"), Some(Rule::GhApiGraphql));
        assert_eq!(
            blind_write("repos/o/r/git/refs/heads/x"),
            Some(Rule::GhApiRef)
        );
        assert_eq!(blind_write("repos/o/r/git/refs"), Some(Rule::GhApiRef));
        assert_eq!(blind_write("repos/o/r/git/refsx"), None);
        assert_eq!(blind_write("repos/o/r/issues"), None);
    }

    #[test]
    fn classifies_writes() {
        let none = BTreeMap::new();
        let scope = ApiScope {
            probe: &Host,
            cwd: "/w",
            worker: false,
        };
        let c = |m: &str, e: &str, b: &str| classify(m, e, b, &none, &scope).ok().flatten();
        assert_eq!(c("GET", "repos/o/r/pulls/5/merge", ""), None);
        assert_eq!(
            c("PUT", "repos/o/r/pulls/5/merge", ""),
            Some(Rule::GhApiMerge)
        );
        assert_eq!(
            c(
                "POST",
                "graphql",
                "mutation { mergePullRequest(input: {}) }"
            ),
            Some(Rule::GhApiGraphql)
        );
        assert_eq!(
            c("POST", "graphql", "updateRefs main"),
            Some(Rule::GhApiGraphql)
        );
        assert_eq!(c("POST", "graphql", "updateRefs feat"), None);
        assert_eq!(
            c("PATCH", "repos/o/r/git/refs/heads/main/", ""),
            Some(Rule::GhApiRef)
        );
        assert_eq!(c("PATCH", "repos/o/r/git/refs/heads/feat", ""), None);
        assert_eq!(
            c(
                "POST",
                "repos/o/r/git/refs",
                r#"{"ref":"refs/heads/master"}"#
            ),
            Some(Rule::GhApiRef)
        );
        assert_eq!(c("PUT", "repos/o/r/contents/f", ""), Some(Rule::GhApiRef));
        assert_eq!(
            c("PUT", "repos/o/r/contents/f", r#"{"branch":"feat"}"#),
            None
        );
        assert_eq!(
            c("DELETE", "repos/o/r/contents/f", r#"{"branch":"main"}"#),
            Some(Rule::GhApiRef)
        );
        assert_eq!(c("PUT", "repos/o/r/contents/f", "a=1&branch=fe%61t"), None);
        assert_eq!(
            c("PUT", "repos/o/r/contents/f", "branch=main"),
            Some(Rule::GhApiRef)
        );
        assert!(classify("PUT", "repos/o/r/contents/f", "branch=%zz", &none, &scope).is_err());
        let fields = BTreeMap::from([("branch".to_owned(), "feat".to_owned())]);
        assert_eq!(
            classify("PUT", "repos/o/r/contents/f", "", &fields, &scope)
                .ok()
                .flatten(),
            None
        );
    }

    #[test]
    fn decodes_as_decode_uri_component() {
        assert_eq!(
            decode_uri_component("a%20b%C3%A9+").ok(),
            Some("a bé+".to_owned())
        );
        assert!(decode_uri_component("%C3").is_err());
        assert!(decode_uri_component("%2").is_err());
        assert!(decode_uri_component("%+1").is_err());
    }
}
