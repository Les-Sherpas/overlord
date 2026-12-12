//! node's `path.resolve(cwd, p)` and `path.basename(p)` as the guard's TS calls them (`src/guard/**`): lexical, on
//! POSIX paths, no filesystem read. Left out: node's fallback to `process.cwd()` for a relative `cwd` (the guard
//! always passes an absolute one) and `basename`'s suffix argument (never used).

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

#[cfg(test)]
mod tests {
    use super::{basename, resolve, tilde};

    #[test]
    fn resolves_lexically_as_node_does() {
        assert_eq!(resolve("/w", "x/../y"), "/w/y");
        assert_eq!(resolve("/w", "/a/./b/"), "/a/b");
        assert_eq!(resolve("/", ".."), "/");
        assert_eq!(resolve("/w", ""), "/w");
    }

    #[test]
    fn tilde_is_the_home_directory_only_when_it_leads() {
        assert_eq!(tilde("~", Some("/home/ann")), "/home/ann");
        assert_eq!(tilde("~/a/../b", Some("/home/ann")), "/home/ann/b");
        assert_eq!(tilde("~/x", None), "~/x");
        assert_eq!(tilde("~ann/x", Some("/home/ann")), "~ann/x");
        assert_eq!(tilde("a/~/x", Some("/home/ann")), "a/~/x");
    }

    #[test]
    fn basename_drops_trailing_slashes() {
        assert_eq!(basename("/a/b/"), "b");
        assert_eq!(basename("/"), "");
        assert_eq!(basename("f"), "f");
    }
}
