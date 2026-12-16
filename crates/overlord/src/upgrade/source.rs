//! Where this host's upgrades come from. A Debian server takes its releases from apt (the `overlord` package):
//! unattended-upgrades installs each one overnight, and Upgrade now hands one to the root `overlord-upgrade.service` at
//! once ([`super::queue`]). A server's compose stack takes them from its host: its nightly `overlord-stack upgrade
//! latest`, and Upgrade now hands one to the host's `overlord-stack-follow.service` through the queue the host shares
//! with the container. Any other container takes them from its image, any other host from however the install was put
//! there: nothing there is handed to a job.
//! The advise pass still learns and announces the newest release.

use std::path::Path;

use overlord_core::Error;

use super::queue::STACK_DIR;

/// Who installs a new release of overlord on this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeSource {
    /// The host's package manager: apt, with unattended-upgrades overnight and the upgrade unit on demand.
    Apt,
    /// A server's compose stack: its host pulls and starts each release's images, nightly and on Upgrade now.
    Stack,
    /// The container image the daemon runs from, with no host job to hand a release to.
    Container,
    /// Neither the upgrade job, apt nor an image is known to own this install: whatever put it there upgrades it.
    Host,
}

impl UpgradeSource {
    /// The source of the host this process runs on: the stack's host in a container that may write
    /// the stack's upgrade queue ([`STACK_DIR`]; a queue docker made for a mount nobody prepared is root's, and no job
    /// watches it), the image in any other container, apt only when the `overlord` package owns files (dpkg's list of
    /// them exists), else the host's own way.
    pub fn of_host() -> UpgradeSource {
        let container =
            if !(Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists()) {
                Containment::None
            } else if rustix::fs::access(
                Path::new(STACK_DIR).join("queue").as_path(),
                rustix::fs::Access::WRITE_OK,
            )
            .is_ok()
            {
                Containment::Stack
            } else {
                Containment::Image
            };
        UpgradeSource::classify(
            container,
            Path::new("/var/lib/dpkg/info/overlord.list").exists(),
        )
    }

    /// The source for a host that runs in a container (`container`), or has the `overlord` package installed.
    pub fn classify(container: Containment, dpkg_owned: bool) -> UpgradeSource {
        if container == Containment::Stack {
            UpgradeSource::Stack
        } else if container == Containment::Image {
            UpgradeSource::Container
        } else if dpkg_owned {
            UpgradeSource::Apt
        } else {
            UpgradeSource::Host
        }
    }

    /// The sentence the web shows in the upgrade dialog: where this host's releases come from.
    pub fn host_says(self) -> &'static str {
        match self {
            UpgradeSource::Apt => {
                "Upgrade now installs the release on this server at once, with apt; apt also installs each new release by itself every night (unattended-upgrades)."
            }
            UpgradeSource::Stack => {
                "Upgrade now has this server's host pull the release's signed images and restart Overlord on them; the host also upgrades to the newest release by itself every night."
            }
            UpgradeSource::Container => {
                "Upgrades come from the host: this runs from a container image, so a new release is a new image."
            }
            UpgradeSource::Host => {
                "Upgrades come from the host: whatever installed Overlord here upgrades it, not this app."
            }
        }
    }

    /// Whether an upgrade job installs a release here when asked (Upgrade now, `overlord upgrade --ref`).
    pub fn installs_now(self) -> bool {
        matches!(self, UpgradeSource::Apt | UpgradeSource::Stack)
    }

    /// Refuse a hand-off to an upgrade job where none installs releases.
    pub fn ensure_installs_now(self) -> Result<(), Error> {
        if self.installs_now() {
            return Ok(());
        }
        Err(Error::refused(format!(
            "{} Upgrade now is not available here.",
            self.host_says()
        )))
    }
}

/// Whether this process runs in a container, and whether its host shares a server stack's upgrade queue with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Containment {
    /// Not in a container.
    None,
    /// In a container whose releases come from its image alone.
    Image,
    /// In a server's compose stack, its host's upgrade queue ([`STACK_DIR`]) mounted.
    Stack,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_host_is_apt_only_when_the_package_owns_the_install() {
        use Containment::{Image, None as Bare};
        use UpgradeSource::{Apt, Container, Host, Stack};
        assert_eq!(UpgradeSource::classify(Image, false), Container);
        assert_eq!(UpgradeSource::classify(Image, true), Container);
        assert_eq!(UpgradeSource::classify(Containment::Stack, false), Stack);
        assert_eq!(UpgradeSource::classify(Bare, true), Apt);
        assert_eq!(UpgradeSource::classify(Bare, false), Host);
        let says = Host.host_says();
        assert!(!says.contains("apt"), "{says}");
    }

    #[test]
    fn apt_and_the_stack_install_now_and_the_rest_leave_it_to_the_host() {
        for source in [UpgradeSource::Apt, UpgradeSource::Stack] {
            assert!(source.installs_now());
            assert!(source.ensure_installs_now().is_ok());
            let says = source.host_says();
            assert!(
                says.contains("Upgrade now") && says.contains("every night"),
                "{says}"
            );
        }
        for source in [UpgradeSource::Container, UpgradeSource::Host] {
            let says = source.host_says();
            assert!(says.starts_with("Upgrades come from the host"), "{says}");
            assert!(!source.installs_now());
            let refused = source.ensure_installs_now().unwrap_err();
            assert_eq!(
                refused.message(),
                format!("{says} Upgrade now is not available here.")
            );
        }
        assert!(UpgradeSource::Container.host_says().contains("image"));
    }
}
