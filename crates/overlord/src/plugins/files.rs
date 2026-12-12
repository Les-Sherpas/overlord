//! The files a `files.read` permission declares (README section 5): absolute or `~/` paths, whose parts may hold `*`
//! (any run of characters inside one part; never across a `/`). [`expand`] turns the declaration into the files that exist
//! now, [`fingerprint`] hashes what moved in them (the `plugin-files` topic's print), [`declared_file`] says whether a
//! path a plugin asks for is one its declaration names, and [`read`] reads it, up to [`READ_MAX_BYTES`].

use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};

/// The most files one declaration expands to: a glob over a huge folder stays bounded.
pub const EXPAND_MAX: usize = 256;

/// Whether `name` fits `pattern`, whose only wildcard is `*`.
fn matches(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, rest) = parts.split_first().unwrap_or((&"", &[]));
    let Some(mut tail) = name.strip_prefix(first) else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return tail.is_empty();
    };
    for part in middle {
        match tail.find(part) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.len() >= last.len() && tail.ends_with(last)
}

fn expand_parts(base: &Path, parts: &[&str], out: &mut Vec<PathBuf>) {
    if out.len() >= EXPAND_MAX {
        return;
    }
    let Some((part, rest)) = parts.split_first() else {
        if base.is_file() {
            out.push(base.to_owned());
        }
        return;
    };
    if !part.contains('*') {
        expand_parts(&base.join(part), rest, out);
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| matches(part, name))
        .collect();
    names.sort();
    for name in names {
        expand_parts(&base.join(&name), rest, out);
    }
}

/// The files that exist for `declared`, `~/` taken as under `home`, in a stable order.
pub fn expand(home: &Path, declared: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in declared {
        let (base, rest) = match path.strip_prefix("~/") {
            Some(rest) => (home.to_owned(), rest),
            None => (PathBuf::from("/"), path.trim_start_matches('/')),
        };
        let parts: Vec<&str> = rest.split('/').collect();
        expand_parts(&base, &parts, &mut out);
    }
    out
}

/// What moved in `files`: each one's modification time (nanoseconds) and size, `null` for none that can be read.
pub fn fingerprint(files: &[PathBuf]) -> Value {
    Value::Array(
        files
            .iter()
            .map(|file| {
                let Ok(meta) = std::fs::metadata(file) else {
                    return Value::Null;
                };
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos().to_string());
                json!([file.to_string_lossy(), mtime, meta.len()])
            })
            .collect(),
    )
}

/// The most `files.read` returns: a bigger file is refused, never cut, since a cut JSON or Markdown file misleads.
pub const READ_MAX_BYTES: u64 = 5 * 1024 * 1024;

/// `path` from the root as `(home's parts, its own parts)`, `~/` taken as under `home`; none for a relative path or
/// one with an empty, `.` or `..` part, a backslash or a NUL.
fn rooted(home: &Path, path: &str) -> Option<(Vec<String>, Vec<String>)> {
    if path.contains(['\0', '\\']) {
        return None;
    }
    let (prefix, rest) = match path.strip_prefix("~/") {
        Some(rest) => (
            home.components()
                .filter_map(|c| match c {
                    Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect(),
            rest,
        ),
        None => (Vec::new(), path.strip_prefix('/')?),
    };
    let rest: Vec<String> = rest.split('/').map(str::to_owned).collect();
    rest.iter()
        .all(|part| !part.is_empty() && part != "." && part != "..")
        .then_some((prefix, rest))
}

/// The absolute file `requested` names when one of the `declared` paths covers it, `~/` taken as under `home` on both
/// sides; none when no declaration does, or `requested` is not an absolute or `~/` path without `.` or `..`. A `*` of
/// a declaration stands for any run inside one part; in `requested` it is a plain character.
pub fn declared_file(home: &Path, declared: &[String], requested: &str) -> Option<PathBuf> {
    let (prefix, rest) = rooted(home, requested)?;
    let wanted: Vec<String> = prefix.into_iter().chain(rest).collect();
    let covers = |pattern: &String| {
        rooted(home, pattern).is_some_and(|(literal, globbed)| {
            wanted.len() == literal.len() + globbed.len()
                && wanted.iter().zip(&literal).all(|(part, home)| part == home)
                && wanted
                    .iter()
                    .skip(literal.len())
                    .zip(&globbed)
                    .all(|(part, glob)| matches(glob, part))
        })
    };
    declared.iter().any(covers).then(|| {
        wanted
            .iter()
            .fold(PathBuf::from("/"), |at, part| at.join(part))
    })
}

/// A declared file as `files.read` returns it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileContent {
    /// Its content, a byte that is not UTF-8 read as U+FFFD.
    pub text: String,
    pub bytes: u64,
    /// Its last modification, epoch seconds; none when the system does not say.
    pub modified_ts: Option<f64>,
}

/// Why a declared file was not read.
#[derive(Debug)]
pub enum ReadRefusal {
    /// No file there (or a folder).
    Missing,
    /// Larger than [`READ_MAX_BYTES`]: its size.
    TooLarge(u64),
    Io(std::io::Error),
}

/// `file`'s content, refused rather than cut past [`READ_MAX_BYTES`] (also when it grows between the size check and the
/// read).
pub fn read(file: &Path) -> Result<FileContent, ReadRefusal> {
    let meta = match std::fs::metadata(file) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Err(ReadRefusal::Missing),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ReadRefusal::Missing),
        Err(e) => return Err(ReadRefusal::Io(e)),
    };
    if meta.len() > READ_MAX_BYTES {
        return Err(ReadRefusal::TooLarge(meta.len()));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(READ_MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(ReadRefusal::Io)?;
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if size > READ_MAX_BYTES {
        return Err(ReadRefusal::TooLarge(size));
    }
    let modified_ts = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64());
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    Ok(FileContent {
        text,
        bytes: size,
        modified_ts,
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{declared_file, matches};

    #[test]
    fn a_star_stands_for_any_run_inside_one_part() {
        assert!(matches("*.md", "a.md"));
        assert!(matches("a*c*e", "abcde"));
        assert!(matches("*", ""));
        assert!(!matches("*.md", "a.mdx"));
        assert!(!matches("a*c", "ab"));
        assert!(!matches("ab*bc", "abc"));
    }

    #[test]
    fn a_requested_path_is_read_only_when_a_declaration_covers_it_in_either_spelling() {
        let home = Path::new("/home/ann");
        let declared = [
            "~/.lavish-axi/state.json".to_owned(),
            "/srv/notes/*.md".to_owned(),
        ];
        let file = |requested: &str| declared_file(home, &declared, requested);
        let state = Some(PathBuf::from("/home/ann/.lavish-axi/state.json"));
        assert_eq!(file("~/.lavish-axi/state.json"), state);
        assert_eq!(file("/home/ann/.lavish-axi/state.json"), state);
        assert_eq!(
            file("/srv/notes/a.md"),
            Some(PathBuf::from("/srv/notes/a.md"))
        );
        for refused in [
            "~/.lavish-axi/other.json",
            "/home/bob/.lavish-axi/state.json",
            "~/.lavish-axi/../.lavish-axi/state.json",
            "/srv/notes/../notes/a.md",
            "/srv/notes/sub/a.md",
            "/srv/notes/a.mdx",
            "/srv/notes//a.md",
            "srv/notes/a.md",
            "~/.lavish-axi/./state.json",
            "",
        ] {
            assert_eq!(file(refused), None, "{refused}");
        }
    }
}
