//! `ecluse.toml`, in the state dir: the queues écluse serves and the fleet's budget. Read at start; a change needs a
//! restart. What changes at run time (pause, halt, a lowered depth) is the store's ([`crate::store`]).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use overlord_core::Error;
use serde::Deserialize;

use crate::model::{QueueKey, RepoName, valid_base};

/// The most entries one queue may build at once, whatever its file says: a depth past 5 has no measurement behind it
/// (designs/merge-queue-algorithm-woodpecker.md §3.2).
pub const MAX_DEPTH: u32 = 5;

/// The check run écluse writes on each queued pull request's head; never counted as one of its own required checks.
pub const CHECK_NAME: &str = "écluse";

/// The whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Seconds between two passes over every queue.
    pub poll_seconds: u64,
    /// Where the HTTP API listens: loopback by default, `0.0.0.0:8791` in the GKE pod (behind its Service and Gateway).
    pub listen: SocketAddr,
    /// The most queue builds in flight across every queue: the fleet's share écluse may hold (Woodpecker schedules in
    /// creation order with no priority, so the queue's builds wait behind, and delay, everyone's).
    pub max_builds: u32,
    /// Where `mq/**` branches are pushed and fetched: `https://github.com/{repo}.git` unless set (a test points it at
    /// a local bare repository; `{repo}` is replaced by `owner/name`).
    pub git_url: String,
    /// API tokens read from files at start, by name (`overlord = "/var/run/ecluse-secrets/api-token"`): on GKE the
    /// token lives in Secret Manager, and `ecluse token add` is for a host where the CLI reaches the store.
    pub api_token_files: std::collections::BTreeMap<String, PathBuf>,
    pub queues: Vec<QueueConfig>,
}

/// One queue as configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueConfig {
    pub key: QueueKey,
    /// How many entries build at once; lowered to 1 at run time after repeated red builds.
    pub depth: u32,
    /// Minutes a candidate may wait for its required checks before it is ejected (`timeout`).
    pub check_timeout_minutes: u32,
    /// The label that queues a pull request; removed by écluse when it ejects one.
    pub label: String,
    /// Check names (`*` matches any run of characters) that must be green on a candidate; empty: every check on it.
    pub queue_checks: Vec<String>,
    /// Check names that must be green on the pull request's head before it is admitted; empty: none.
    pub admission_checks: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(default = "default_poll")]
    poll_seconds: u64,
    #[serde(default = "default_listen")]
    listen: String,
    #[serde(default = "default_max_builds")]
    max_builds: u32,
    #[serde(default = "default_git_url")]
    git_url: String,
    #[serde(default)]
    api_token_files: std::collections::BTreeMap<String, PathBuf>,
    #[serde(default, rename = "queue")]
    queues: Vec<FileQueue>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQueue {
    repo: String,
    base: String,
    #[serde(default = "default_depth")]
    depth: u32,
    #[serde(default = "default_timeout")]
    check_timeout_minutes: u32,
    #[serde(default = "default_label")]
    label: String,
    #[serde(default)]
    queue_checks: Vec<String>,
    #[serde(default)]
    admission_checks: Vec<String>,
}

fn default_poll() -> u64 {
    20
}
fn default_listen() -> String {
    "127.0.0.1:8791".to_owned()
}
fn default_max_builds() -> u32 {
    2
}
fn default_git_url() -> String {
    "https://github.com/{repo}.git".to_owned()
}
fn default_depth() -> u32 {
    1
}
fn default_timeout() -> u32 {
    60
}
fn default_label() -> String {
    "queue".to_owned()
}

impl Config {
    pub const FILE: &'static str = "ecluse.toml";

    pub fn path(state_dir: &Path) -> PathBuf {
        state_dir.join(Self::FILE)
    }

    /// The file at `path`: [`Config::path`] of the state dir unless `--config` names another (on GKE a `ConfigMap`).
    pub fn load(path: &Path) -> Result<Config, Error> {
        let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, &e))?;
        Self::parse(&text)
            .map_err(|e| Error::refused(format!("{}: {}", path.display(), e.message())))
    }

    pub fn parse(text: &str) -> Result<Config, Error> {
        let file: FileConfig = toml::from_str(text).map_err(|e| Error::refused(e.to_string()))?;
        if !(5..=600).contains(&file.poll_seconds) {
            return Err(Error::refused(format!(
                "poll_seconds = {}: between 5 and 600 (GitHub's rate limit is 5000 calls an hour per installation)",
                file.poll_seconds
            )));
        }
        let listen: SocketAddr = file.listen.parse().map_err(|_| {
            Error::refused(format!("listen = {:?}: expected host:port", file.listen))
        })?;
        if file.max_builds == 0 {
            return Err(Error::refused(
                "max_builds = 0: no queue could ever build; at least 1",
            ));
        }
        if !file.git_url.contains("{repo}") {
            return Err(Error::refused(format!(
                "git_url = {:?} has no {{repo}}",
                file.git_url
            )));
        }
        let mut queues: Vec<QueueConfig> = Vec::with_capacity(file.queues.len());
        for q in file.queues {
            let repo = RepoName::parse(&q.repo)?;
            valid_base(&q.base)?;
            let key = QueueKey { repo, base: q.base };
            if !(1..=MAX_DEPTH).contains(&q.depth) {
                return Err(Error::refused(format!(
                    "queue {key}: depth = {}: between 1 and {MAX_DEPTH}",
                    q.depth
                )));
            }
            if q.check_timeout_minutes == 0 {
                return Err(Error::refused(format!(
                    "queue {key}: check_timeout_minutes = 0"
                )));
            }
            if q.label.trim().is_empty() {
                return Err(Error::refused(format!("queue {key}: label is empty")));
            }
            if queues
                .iter()
                .any(|o| o.key.repo.key() == key.repo.key() && o.key.base == key.base)
            {
                return Err(Error::refused(format!("queue {key} is configured twice")));
            }
            queues.push(QueueConfig {
                key,
                depth: q.depth,
                check_timeout_minutes: q.check_timeout_minutes,
                label: q.label,
                queue_checks: q.queue_checks,
                admission_checks: q.admission_checks,
            });
        }
        Ok(Config {
            poll_seconds: file.poll_seconds,
            listen,
            max_builds: file.max_builds,
            git_url: file.git_url,
            api_token_files: file.api_token_files,
            queues,
        })
    }

    /// The queue configured for `repo` (any case) and `base`.
    pub fn queue(&self, repo: &RepoName, base: &str) -> Option<&QueueConfig> {
        self.queues
            .iter()
            .find(|q| q.key.repo.key() == repo.key() && q.key.base == base)
    }

    pub fn git_url_for(&self, repo: &RepoName) -> String {
        self.git_url.replace("{repo}", &repo.to_string())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn a_queue_takes_the_defaults_it_does_not_name() {
        let c =
            Config::parse("[[queue]]\nrepo = \"Les-Sherpas/mimic\"\nbase = \"main\"\n").unwrap();
        assert_eq!(c.poll_seconds, 20);
        assert_eq!(c.max_builds, 2);
        assert_eq!(c.listen.to_string(), "127.0.0.1:8791");
        let q = &c.queues[0];
        assert_eq!(
            (q.depth, q.check_timeout_minutes, q.label.as_str()),
            (1, 60, "queue")
        );
        assert_eq!(q.queue_checks, Vec::<String>::new());
        assert_eq!(
            c.git_url_for(&q.key.repo),
            "https://github.com/Les-Sherpas/mimic.git"
        );
        assert!(
            c.queue(&RepoName::parse("les-sherpas/MIMIC").unwrap(), "main")
                .is_some()
        );
        assert!(c.queue(&q.key.repo, "dev").is_none());
    }

    #[test]
    fn a_file_that_cannot_run_is_refused_naming_the_value() {
        let cases = [
            ("poll_seconds = 1", "poll_seconds = 1"),
            ("max_builds = 0", "max_builds = 0"),
            ("git_url = \"https://x\"", "has no {repo}"),
            (
                "[[queue]]\nrepo = \"a/b\"\nbase = \"main\"\ndepth = 6",
                "depth = 6",
            ),
            (
                "[[queue]]\nrepo = \"a/b\"\nbase = \"main\"\ndepth = 0",
                "depth = 0",
            ),
            ("[[queue]]\nrepo = \"ab\"\nbase = \"main\"", "no repository"),
            (
                "[[queue]]\nrepo = \"a/b\"\nbase = \"a..b\"",
                "no branch name",
            ),
            (
                "[[queue]]\nrepo = \"a/b\"\nbase = \"main\"\n[[queue]]\nrepo = \"A/B\"\nbase = \"main\"",
                "twice",
            ),
            ("surprise = 1", "unknown field"),
        ];
        for (text, said) in cases {
            let e = Config::parse(text).unwrap_err();
            assert!(e.message().contains(said), "{text}: {}", e.message());
        }
    }
}
