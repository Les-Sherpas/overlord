//! The update channel (`upgrade.channel`): where the release check reads the newest version and where `overlord
//! upgrade` downloads the runtime. Mimic's Software Update source, mirrored: Les-Sherpas/overlord's own GitHub
//! Releases (`vX.Y.Z`), or the copy the Les-Sherpas Homebrew tap keeps of each (`overlord-vX.Y.Z` releases of
//! Les-Sherpas/homebrew-tap (the `release / tap` job of `.github/workflows/release.yml`), whose `Casks/overlord.rb` names the version on
//! offer. Both are read with `gh` ([`super::release`]), each needing read access to its own repository only.
//!
//! The host workspace stores the choice, as it stores `upgrade.auto`. Switching never downgrades: only a version past
//! the installed one is offered, so a channel behind the install offers nothing until it passes it.

use overlord_core::version::{RELEASE_REPO, SemVer};
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::{Deserialize, Serialize};

use crate::config::stored::UPGRADE_CHANNEL;
use crate::store::stored::stored_choice;
use crate::store::workspaces::host_workspace;

/// The tap the Les-Sherpas channel reads.
pub const TAP_REPO: &str = "Les-Sherpas/homebrew-tap";
/// The tap's manifest: its `version "X.Y.Z"` line names the release the tap ships.
pub const TAP_CASK: &str = "Casks/overlord.rb";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    /// Les-Sherpas/overlord's GitHub Releases; `spare-cycles` is the name it had before the move.
    #[default]
    #[serde(alias = "spare-cycles")]
    Repository,
    /// Les-Sherpas/homebrew-tap's copy of each release.
    HomebrewTap,
}

impl Channel {
    /// The values `upgrade.channel` takes, the default first.
    pub const VALUES: [&'static str; 2] =
        [Channel::Repository.value(), Channel::HomebrewTap.value()];

    /// The stored value.
    pub const fn value(self) -> &'static str {
        match self {
            Channel::Repository => "repository",
            Channel::HomebrewTap => "homebrew-tap",
        }
    }

    /// What the settings picker shows: Mimic's own titles.
    pub const fn title(self) -> &'static str {
        match self {
            Channel::Repository => "Les-Sherpas/overlord GitHub Releases",
            Channel::HomebrewTap => "Les-Sherpas Homebrew Tap",
        }
    }

    /// The channel a stored value names; `None` for anything else.
    pub fn of_value(text: &str) -> Option<Channel> {
        [Channel::Repository, Channel::HomebrewTap]
            .into_iter()
            .find(|c| c.value() == text)
    }

    /// The repository whose releases carry the runtime.
    pub const fn repo(self) -> &'static str {
        match self {
            Channel::Repository => RELEASE_REPO,
            Channel::HomebrewTap => TAP_REPO,
        }
    }

    /// The tag of `version`'s release on this channel: the tap prefixes its tags, since it carries other apps' too.
    pub fn tag(self, version: SemVer) -> String {
        match self {
            Channel::Repository => version.tag(),
            Channel::HomebrewTap => format!("overlord-v{version}"),
        }
    }

    /// The version a tag of this channel names; `None` for another channel's tag or another app's.
    pub fn version_of_tag(self, tag: &str) -> Option<SemVer> {
        match self {
            Channel::Repository => SemVer::of_tag(tag),
            Channel::HomebrewTap => SemVer::parse(tag.strip_prefix("overlord-v")?),
        }
    }
}

/// The channel workspace `key` stores; the repository channel when it stores none or an unknown value.
pub fn channel_in(db: &Db, key: &str) -> Result<Channel, Error> {
    let value = stored_choice(
        db,
        key,
        UPGRADE_CHANNEL,
        &Channel::VALUES,
        Channel::Repository.value(),
    )?;
    Ok(Channel::of_value(value).unwrap_or_default())
}

/// The host workspace's channel: the one the advise pass and the upgrade job follow.
pub fn host_channel_in(db: &Db, env: &Env) -> Result<Channel, Error> {
    channel_in(db, &host_workspace(db, env, "OVERLORD_UPGRADE_WORKSPACE")?)
}

/// [`host_channel_in`] read from the database `env` names, for a process holding none (the CLI, the upgrade job).
/// The repository channel when there is no database yet (a scratch root, a first install).
pub fn host_channel(env: &Env) -> Result<Channel, Error> {
    let path = overlord_db::path_in(overlord_core::state::StateDir::resolve(env)?.path());
    if !path.exists() {
        return Ok(Channel::default());
    }
    host_channel_in(&Db::open(&path, env)?, env)
}

/// The version the tap's cask ships: its first `version "X.Y.Z"` line; `None` when it has none.
pub fn cask_version(cask: &str) -> Option<SemVer> {
    cask.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("version \"")?;
        SemVer::parse(rest.split_once('"')?.0)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_cache_written_under_the_old_channel_name_still_reads() {
        let old: Channel = serde_json::from_str("\"spare-cycles\"").unwrap();
        assert_eq!(old, Channel::Repository);
        assert_eq!(serde_json::to_string(&old).unwrap(), "\"repository\"");
    }

    #[test]
    fn each_channel_reads_only_its_own_tags() {
        let v = SemVer::parse("1.2.3").unwrap();
        assert_eq!(Channel::Repository.tag(v), "v1.2.3");
        assert_eq!(Channel::HomebrewTap.tag(v), "overlord-v1.2.3");
        for c in [Channel::Repository, Channel::HomebrewTap] {
            assert_eq!(c.version_of_tag(&c.tag(v)), Some(v));
        }
        assert_eq!(Channel::Repository.version_of_tag("overlord-v1.2.3"), None);
        assert_eq!(Channel::HomebrewTap.version_of_tag("v1.2.3"), None);
        assert_eq!(Channel::HomebrewTap.version_of_tag("mimic-v1.2.3"), None);
    }

    #[test]
    fn stored_values_round_trip_and_serialize_as_stored() {
        for c in [Channel::Repository, Channel::HomebrewTap] {
            assert_eq!(Channel::of_value(c.value()), Some(c));
            assert_eq!(serde_json::to_value(c).unwrap(), c.value());
        }
        assert_eq!(Channel::VALUES[0], Channel::default().value());
        assert_eq!(Channel::of_value("homebrewTap"), None);
    }

    #[test]
    fn the_cask_version_is_its_first_version_line() {
        let cask = "cask \"overlord\" do\n  version \"0.7.1\"\n  sha256 \"00\"\n  # version \"9.9.9\"\nend\n";
        assert_eq!(cask_version(cask), SemVer::parse("0.7.1"));
        assert_eq!(
            cask_version("cask \"overlord\" do\n  version \"latest\"\nend"),
            None
        );
        assert_eq!(cask_version(""), None);
    }

    #[test]
    fn a_workspace_storing_nothing_or_junk_is_on_spare_cycles() {
        let db = overlord_db::testdb();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1)",
                [],
            )
            .unwrap();
        assert_eq!(channel_in(&db, "/w").unwrap(), Channel::Repository);
        crate::store::stored::store_value(&db, "/w", UPGRADE_CHANNEL, "homebrew-tap", 1.0).unwrap();
        assert_eq!(channel_in(&db, "/w").unwrap(), Channel::HomebrewTap);
        crate::store::stored::store_value(&db, "/w", UPGRADE_CHANNEL, "brew", 2.0).unwrap();
        assert_eq!(channel_in(&db, "/w").unwrap(), Channel::Repository);
    }
}
