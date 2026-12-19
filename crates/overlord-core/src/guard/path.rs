//! `resolve(cwd, p)` and `basename(p)`, as node's `path.resolve` and `path.basename` compute them: lexical, on POSIX
//! paths, no filesystem read. `cwd` is always absolute (no fallback to the process's directory), and `basename` takes
//! no suffix.

/// `path` against `cwd`: an absolute `path` as it is, else `cwd/path`; `.` and `..` folded (`..` stays at the root),
/// no trailing slash but on `/` itself. An empty `path` gives `cwd`, normalized.
pub fn resolve(cwd: &str, path: &str) -> String {
    let joined = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("{cwd}/{path}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    format!("/{}", parts.join("/"))
}

/// `path` with a leading `~` or `~/` replaced by `home`, normalized as [`resolve`] does; as given when it holds none, or
/// when `home` is unknown.
pub fn tilde(path: &str, home: Option<&str>) -> String {
    match home {
        Some(home) if path == "~" || path.starts_with("~/") => {
            let after = path.get(1..).unwrap_or_default();
            resolve(home, after.strip_prefix('/').unwrap_or(after))
        }
        _ => path.to_owned(),
    }
}

/// The last part of `path`, its trailing slashes dropped first; `""` for `/`.
pub fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed
        .rsplit_once('/')
        .map_or(trimmed, |(_, last)| last)
        .to_owned()
}
