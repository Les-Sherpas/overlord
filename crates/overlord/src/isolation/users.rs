//! The host's Unix users and groups as `/etc/passwd` and `/etc/group` list them: the session users, the code user and
//! their groups are local accounts the host's configuration makes (overlord-ansible), so no NSS lookup is needed.

use std::path::{Path, PathBuf};

use overlord_core::Error;

/// One account of `/etc/passwd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixUser {
    pub name: String,
    pub uid: u32,
    /// Its primary group: for a session user, the private group its session's area is shared with overlordd through.
    pub gid: u32,
    pub home: PathBuf,
}

/// One group of `/etc/group`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixGroup {
    pub name: String,
    pub gid: u32,
    pub members: Vec<String>,
}

/// The accounts and groups read once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserDb {
    pub users: Vec<UnixUser>,
    pub groups: Vec<UnixGroup>,
}

impl UserDb {
    /// `/etc/passwd` and `/etc/group`.
    pub fn system() -> Result<UserDb, Error> {
        UserDb::read(Path::new("/etc/passwd"), Path::new("/etc/group"))
    }

    pub fn read(passwd: &Path, group: &Path) -> Result<UserDb, Error> {
        let passwd = std::fs::read_to_string(passwd).map_err(|e| Error::io(passwd, &e))?;
        let group = std::fs::read_to_string(group).map_err(|e| Error::io(group, &e))?;
        Ok(UserDb::parse(&passwd, &group))
    }

    /// Lines that do not parse (a comment, a NIS `+` entry) are skipped.
    pub fn parse(passwd: &str, group: &str) -> UserDb {
        let users = passwd
            .lines()
            .filter_map(|line| {
                let mut f = line.split(':');
                let name = f.next()?;
                let _password = f.next()?;
                let uid = f.next()?.parse().ok()?;
                let gid = f.next()?.parse().ok()?;
                let _gecos = f.next()?;
                let home = f.next()?;
                (!name.is_empty()).then(|| UnixUser {
                    name: name.to_owned(),
                    uid,
                    gid,
                    home: PathBuf::from(home),
                })
            })
            .collect();
        let groups = group
            .lines()
            .filter_map(|line| {
                let mut f = line.split(':');
                let name = f.next()?;
                let _password = f.next()?;
                let gid = f.next()?.parse().ok()?;
                let members = f
                    .next()
                    .unwrap_or("")
                    .split(',')
                    .filter(|m| !m.is_empty())
                    .map(str::to_owned)
                    .collect();
                (!name.is_empty()).then(|| UnixGroup {
                    name: name.to_owned(),
                    gid,
                    members,
                })
            })
            .collect();
        UserDb { users, groups }
    }

    pub fn user(&self, name: &str) -> Option<&UnixUser> {
        self.users.iter().find(|u| u.name == name)
    }

    #[cfg(test)]
    pub fn user_by_uid(&self, uid: u32) -> Option<&UnixUser> {
        self.users.iter().find(|u| u.uid == uid)
    }

    pub fn group(&self, name: &str) -> Option<&UnixGroup> {
        self.groups.iter().find(|g| g.name == name)
    }

    /// `user`'s supplementary groups: every group listing it as a member, its primary group first.
    pub fn groups_of(&self, user: &UnixUser) -> Vec<u32> {
        let mut gids = vec![user.gid];
        for group in &self.groups {
            if group.members.contains(&user.name) && !gids.contains(&group.gid) {
                gids.push(group.gid);
            }
        }
        gids
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
        overlord:x:1000:1000::/var/lib/overlord:/bin/bash\n\
        # a comment\n\
        overlord-s01:x:1101:1101::/var/lib/overlord-slots/overlord-s01:/usr/sbin/nologin\n\
        +nis\n";
    const GROUP: &str = "root:x:0:\n\
        overlord:x:1000:\n\
        overlord-s01:x:1101:overlord\n\
        overlord-agents:x:1100:overlord,overlord-s01\n";

    #[test]
    fn accounts_and_groups_are_read_and_a_users_groups_start_with_its_own() {
        let db = UserDb::parse(PASSWD, GROUP);
        let slot = db.user("overlord-s01").unwrap();
        assert_eq!((slot.uid, slot.gid), (1101, 1101));
        assert_eq!(
            slot.home,
            PathBuf::from("/var/lib/overlord-slots/overlord-s01")
        );
        assert_eq!(db.groups_of(slot), vec![1101, 1100]);
        let overlord = db.user("overlord").unwrap();
        assert_eq!(db.groups_of(overlord), vec![1000, 1101, 1100]);
        assert_eq!(db.user_by_uid(0).map(|u| u.name.as_str()), Some("root"));
        assert!(db.user("+nis").is_none());
        assert_eq!(db.group("overlord-agents").map(|g| g.gid), Some(1100));
    }
}
