//! The overlord Debian package and the apt upgrade job agree with overlordd's side of the hand-off
//! (`UpgradeJob::Apt`): the package ships the job's units and script where they name each other, the path unit watches
//! the request overlordd writes, the daemon's unit may write there, and the job's log and result are where overlordd
//! reads them. Every `${OVERLORD_*}` of nfpm.yaml is one build-deb.sh fills.

use std::path::{Path, PathBuf};

use yaml_rust2::{Yaml, YamlLoader};

use crate::upgrade::queue::{APT_DIR, APT_UNIT, UpgradeJob};

fn linux(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging/linux")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every value of `key` in a systemd unit, in order.
fn unit_values<'a>(unit: &'a str, key: &str) -> Vec<&'a str> {
    unit.lines()
        .filter_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
        .collect()
}

/// `dst` → (`src` placeholder, mode) of nfpm.yaml's `contents`.
fn contents(nfpm: &Yaml) -> Vec<(String, String, Option<i64>)> {
    nfpm["contents"]
        .as_vec()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["dst"].as_str().unwrap().to_owned(),
                c["src"].as_str().unwrap().to_owned(),
                c["file_info"]["mode"].as_i64(),
            )
        })
        .collect()
}

fn job() -> UpgradeJob {
    UpgradeJob::Apt {
        dir: PathBuf::from(APT_DIR),
    }
}

#[test]
fn the_package_ships_the_upgrade_job_its_units_and_its_maintainer_scripts() {
    let nfpm = YamlLoader::load_from_str(&linux("nfpm.yaml"))
        .unwrap()
        .remove(0);
    let shipped = contents(&nfpm);
    let find = |dst: &str| {
        shipped
            .iter()
            .find(|(d, _, _)| d == dst)
            .unwrap_or_else(|| panic!("nfpm.yaml ships no {dst}: {shipped:?}"))
            .clone()
    };
    let service = format!("/lib/systemd/system/{APT_UNIT}.service");
    let path = format!("/lib/systemd/system/{APT_UNIT}.path");
    let unit = linux(&format!("{APT_UNIT}.service"));
    let exec = unit_values(&unit, "ExecStart");
    assert_eq!(exec.len(), 1, "{unit}");
    // nfpm reads an octal mode as written: 0755 parses as the integer 755.
    assert_eq!(find(exec[0]).2, Some(755), "the job runs {}", exec[0]);
    assert_eq!(find(&service).2, Some(644));
    assert_eq!(find(&path).2, Some(644));
    assert_eq!(
        nfpm["scripts"]["postinstall"].as_str(),
        Some("${OVERLORD_POSTINST}")
    );
    assert_eq!(
        nfpm["scripts"]["preremove"].as_str(),
        Some("${OVERLORD_PRERM}")
    );

    // build-deb.sh fills every placeholder, with the file of packaging/linux it names.
    let build = linux("build-deb.sh");
    let text = linux("nfpm.yaml");
    let mut placeholders: Vec<&str> = text
        .match_indices("${OVERLORD_")
        .map(|(at, _)| {
            let rest = &text[at..];
            &rest[..=rest.find('}').unwrap()]
        })
        .collect();
    placeholders.sort_unstable();
    placeholders.dedup();
    assert!(placeholders.len() >= 10, "{placeholders:?}");
    for p in placeholders {
        let sed = format!("s|\\{p}|");
        assert!(build.contains(&sed), "build-deb.sh never fills {p}");
    }
    for file in [
        "overlord-upgrade.sh",
        "overlord-upgrade.service",
        "overlord-upgrade.path",
        "overlord.postinst",
        "overlord.prerm",
    ] {
        assert!(
            build.contains(&format!("$here/{file}|")),
            "build-deb.sh packs no {file}"
        );
        linux(file);
    }
}

#[test]
fn the_path_unit_watches_the_request_overlordd_queues_and_the_daemon_may_write_it() {
    let path = linux(&format!("{APT_UNIT}.path"));
    let queued = job().queue().join("request");
    assert_eq!(unit_values(&path, "PathExists"), [queued.to_str().unwrap()]);
    assert_eq!(unit_values(&path, "Unit"), [format!("{APT_UNIT}.service")]);
    assert_eq!(unit_values(&path, "WantedBy"), ["paths.target"]);

    // ProtectSystem=strict leaves the daemon read-only outside its ReadWritePaths: the queue must be one of them.
    let daemon = linux("overlord.service");
    let writable: Vec<&str> = unit_values(&daemon, "ReadWritePaths")
        .iter()
        .flat_map(|v| v.split_whitespace())
        .collect();
    let queue = format!("-{}", job().queue().display());
    assert!(writable.contains(&queue.as_str()), "{writable:?}");
    assert_eq!(unit_values(&daemon, "NoNewPrivileges"), ["true"]);

    // The postinst makes the root dir and the daemon's queue, and turns the watch on.
    let postinst = linux("overlord.postinst");
    assert!(
        postinst.contains(&format!("install -d -o root -g root -m 0755 {APT_DIR}\n")),
        "{postinst}"
    );
    assert!(
        postinst.contains(&format!(
            "install -d -o overlord -g overlord -m 0755 {}\n",
            job().queue().display()
        )),
        "{postinst}"
    );
    assert!(
        postinst.contains(&format!("systemctl enable --now {APT_UNIT}.path")),
        "{postinst}"
    );
}

#[test]
fn the_job_logs_and_records_its_result_where_overlordd_reads_them() {
    let unit = linux(&format!("{APT_UNIT}.service"));
    assert_eq!(unit_values(&unit, "Type"), ["oneshot"]);
    assert_eq!(
        unit_values(&unit, "User"),
        Vec::<&str>::new(),
        "the job runs as root"
    );
    assert_eq!(
        unit_values(&unit, "StandardOutput"),
        [format!("truncate:{}", job().log().display())]
    );
    let script = linux("overlord-upgrade.sh");
    assert!(
        script.contains(&format!("dir=${{OVERLORD_UPGRADE_DIR:-{APT_DIR}}}\n")),
        "{script}"
    );
    assert_eq!(job().last(), Path::new(APT_DIR).join("last"));
    assert!(
        script.contains("mv -f \"$dir/last.tmp\" \"$dir/last\""),
        "{script}"
    );
}

/// Every apt-get the root job runs sees the Sherpas sources alone: an explicit `overlord=<version>` overrides any apt
/// pin, so another configured origin publishing a package named overlord must not be in the job's sources at all.
#[test]
fn the_job_refreshes_and_installs_overlord_from_the_sherpas_sources_alone() {
    let script = linux("overlord-upgrade.sh");
    assert!(
        script.contains(
            "only_sherpas=(-o Dir::Etc::SourceList=/dev/null -o Dir::Etc::SourceParts=\"$parts\")\n"
        ),
        "{script}"
    );
    // `$parts` holds only what names apt.sherpas.com: the matching deb lines of *.list, the matching stanzas of *.sources.
    let into_parts: Vec<&str> = script
        .lines()
        .filter(|l| l.contains("\"$parts/"))
        .map(str::trim)
        .collect();
    assert_eq!(
        into_parts,
        [
            r#"grep -E '^[[:space:]]*deb[[:space:]].*apt\.sherpas\.com' "$f" >>"$parts/sherpas.list" || true"#,
            r#"awk -v RS= -v ORS='\n\n' '/apt\.sherpas\.com/' "$f" >>"$parts/sherpas.sources""#,
        ]
    );
    let calls: Vec<&str> = script
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("apt-get "))
        .collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    for call in &calls {
        assert!(call.contains("\"${only_sherpas[@]}\""), "{call}");
    }
    let install = script
        .split("apt-get -q -y")
        .nth(1)
        .and_then(|rest| rest.split("|| rc=$?").next())
        .unwrap_or_default();
    assert!(
        install.contains("install --no-install-recommends \"${follow[@]}\" \"overlord=$target\"")
            && !install.contains("allow-downgrades"),
        "{install}"
    );
    // Only where root marked the host a node following its central may the install go down or change a held package.
    let follow: Vec<&str> = script
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("follow=") || l.contains("follow-central\" ]"))
        .collect();
    assert_eq!(
        follow,
        [
            "follow=()",
            r#"if [ -f "$dir/follow-central" ] && [ ! -L "$dir/follow-central" ]; then"#,
            "follow=(--allow-downgrades --allow-change-held-packages)",
        ]
    );
}
