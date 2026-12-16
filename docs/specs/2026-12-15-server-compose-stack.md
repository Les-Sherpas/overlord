# The Overlord server as a compose stack

An Overlord server (overlord-srv and every `overlord_servers` host of overlord-ansible) runs as one docker-compose
project on its Linux host, with no resource cap on anything Overlord runs. It replaces overlord-ansible's server roles
(`overlord`, `session_isolation`, `mimic_hub`, `vigie`, `tools`, `vaults`, `shell`, `sherpas_apt`, and Caddy in
`edge`); what stays on the host is a small play (§7). Files: `docker/server/` (images, compose, scripts),
`.github/workflows/release.yml` job `servers` and `scripts/ci/linux-server-image.sh` (publishing). The Mac/Colima stack (root `docker-compose.yml`, `docker/mem-guard`,
`docker/disk-gc`, `docker/launchd/`) is a separate stack and keeps its caps and guards; nothing here uses them.

## 1. Principles

- **No caps.** No `cpus`, `mem_limit`, `memswap_limit`, `pids_limit`, blkio, `cpu_shares`, no `MemoryHigh`;
  `nofile` raised to 1048576; `ipc: host` for overlordd, so `/dev/shm` is the host's and not a 64 MB tmpfs. The host's
  swap file and swappiness (host play) are the only memory policy.
- **No overhead on hot paths.** `network_mode: host` for every service: loopback between services, the tailnet and the
  public interface as the host has them, no NAT, no userland proxy. Every path a build, a session or a daemon writes is a
  bind mount of the host disk at the **same absolute path**; no named volume; root filesystems are `read_only`, and
  `/tmp`, `/var/tmp` are binds of `/var/lib/overlord-tmp`, so nothing writes a container's overlayfs. seccomp and
  AppArmor are `unconfined` for `overlord` and `chrome`: agents' builds and Chrome's sandbox make user namespaces, which
  Docker's default profiles refuse (the systemd unit had no `SystemCallFilter` either).
- **Same paths, same ids.** State, workspaces, worktrees, caches and the session areas keep their host paths, so every
  stored path stays valid; every account has a fixed id in the image (§3) and the host's files carry those ids.
- **Least privilege per service.** `cap_drop: [ALL]`, `no-new-privileges` everywhere; each service adds only what its
  systemd unit had. Never `privileged`, never the Docker socket in a container.
- **Upgrades are images.** A release publishes signed images; the host verifies the signature, pins digests and runs
  `docker compose up -d` (§6). overlordd reports `UpgradeSource::Stack`: nothing inside upgrades itself; Upgrade now
  queues a request the host's `overlord-stack follow` runs.

## 2. Services

One image, `overlord-server`, runs every service but Chrome; `overlord-chrome` is it plus Chrome. Each service starts
its entrypoint (`docker/server/entrypoint <role>`) as root with only the capabilities below, and execs its program
under setpriv as its own user, with only the listed capabilities ambient.

| Service | Runs as | `cap_add` (ambient after the drop) | Listens | Writes (bind mounts, same path) |
|---|---|---|---|---|
| `setup` (one-shot, first) | root | CHOWN, DAC_OVERRIDE, FOWNER, SETUID, SETGID, FSETID (root has only gid 0: without FSETID its `chmod g+s` clears the setgid bit on the shared directories) | – | every root below: owners, modes |
| `mimic` | mimic | SETUID, SETGID (none) | 127.0.0.1:8080 | /var/lib/mimic |
| `overlord` | overlord | SETUID, SETGID, KILL (all three) | 127.0.0.1:7380 | /var/lib/overlord, -sessions, -slots, -code; /run/overlord-chrome |
| `vigie` (profile) | overlord | SETUID, SETGID (none) | 127.0.0.1:8790 | ~overlord/.local/state/vigie, ~overlord/.config/vigie |
| `chrome` (profile) | overlord-chrome | SETUID, SETGID (none) | /run/overlord-chrome/cdp.sock only | /var/lib/overlord-chrome, /run/overlord-chrome |
| `caddy` (profile `edge`) | caddy | SETUID, SETGID, NET_BIND_SERVICE (the last) | :443 | /var/lib/caddy |

Order: `setup` completed → `mimic` → `overlord` → the profiles. `restart: unless-stopped`; logs go to the host's journal.

Why setpriv and not `user:`: Docker gives a non-root container user no ambient capability, and overlordd's spawner
needs CAP_SETUID/SETGID/KILL ambient (`isolation::caps::require_spawner_caps`). The `overlord` role sets umask 0007 and
execs `setpriv --reuid overlord --regid overlord --init-groups --inh-caps -all,+setuid,+setgid,+kill --ambient-caps
+setuid,+setgid,+kill --no-new-privs`, what `overlord.service.d/50-session-isolation.conf` did; the container's bounding
set is already those three. overlordd drops all three at start and keeps them only in `overlord __spawner`, which execs
every session through `/usr/bin/setpriv`. The container's `/proc` is not `hidepid` (the spawner reaps by scanning it).

Chrome (server-chrome-live-view owns the runtime contract, docs/specs/2026-12-15-server-chrome.md): `overlord
__browser-host` runs Chrome on a pipe and serves CDP on `/run/overlord-chrome/cdp.sock` (0660 overlord-chrome:overlord-cdp
in a 0750 directory); overlordd's user is in overlord-cdp, no session user is; no TCP port. `shm_size: 2g`.

## 3. Accounts (fixed in the image)

| Name | uid | Primary group (gid) | Supplementary | Home |
|---|---|---|---|---|
| overlord | 1000 | overlord (1000) | overlord-agents, overlord-cdp, overlord-main, overlord-s01…s32 | /var/lib/overlord |
| – | – | overlord-agents (2000) | – | – |
| overlord-code | 2001 | overlord-code (2001) | overlord-agents | /var/lib/overlord-code |
| overlord-main | 2002 | overlord-main (2002) | overlord-agents | /var/lib/overlord-slots/overlord-main |
| overlord-s01…s32 | 2101…2132 | own, same number | overlord-agents | /var/lib/overlord-slots/overlord-sNN |
| overlord-chrome | 2200 | overlord-cdp (2201) | – | /var/lib/overlord-chrome |
| mimic | 2300 | mimic (2300) | – | /var/lib/mimic |
| caddy | 2400 | caddy (2400) | – | /var/lib/caddy |

`OVERLORD_SESSION_POOL_SIZE` (default 16, 1…32) picks how many pool users overlordd leases (`OVERLORD_SESSION_USERS`).
`docker/server/renumber-accounts` gives a host's existing accounts these numbers once, re-owning their files (outside
/var/lib/docker and /var/lib/containerd, whose image layers keep their own numbers), so the systemd install and the
stack read the same disk and a rollback needs no chown.

## 4. Host layout

| Path | What | Owner, mode |
|---|---|---|
| /opt/overlord-stack/compose.yml | extracted from the verified image (`/usr/local/share/overlord-server/compose.yml`) | root 0644 |
| /opt/overlord-stack/host.env | the host's settings (host play): sesame workload, profiles, backup, Vigie, names | root 0600 |
| /opt/overlord-stack/images.env, images.env.previous | image digests now and before the last upgrade (`overlord-stack`) | root 0644 |
| /usr/local/sbin/overlord-stack | the host CLI (§6), from the verified image | root 0755 |
| /etc/overlord/overlord.env | overlordd's environment (ids and addresses; host play) | root:overlord 0640 |
| /etc/overlord/cosign.pub | the release signing key (host play, pinned in overlord-ansible) | root 0644 |
| /etc/overlord/sesame.key | this server's workload key for the credential broker (`sesame keygen`, host play) | root 0600 |
| /etc/caddy/aws-credentials | Route53 DNS-01 credentials (host play, from 1Password) | caddy 0600 |
| /var/lib/overlord, -sessions, -slots, -code | overlordd's home, session areas, slot homes, code user | as session isolation |
| /var/lib/mimic | the hub (HOME; MIMIC_HOME=/var/lib/mimic/state) | mimic 0750 |
| /var/lib/overlord-chrome, /run/overlord-chrome | Chrome's profile, its socket dir | overlord-chrome, 0700 / 0750 |
| /var/lib/overlord-tmp | every service's /tmp and overlordd's /var/tmp | root 1777 |
| /var/lib/caddy | certificates | caddy 0700 |
| /usr/local/share/oh-my-zsh-custom | the `ops`/`bws` shell functions (host play's roles/shell file), mounted read-only into overlordd's container | root 0755 |

## 5. `setup`, at every `up`

`docker/server/setup` does to the data what the roles did at every apply: the 0711/0700 directories and 0600 secrets of
roles base, overlord and session_isolation (`isolation.yml`, `share-tree.sh` unchanged), the slots' homes, the services'
directories, `~overlord/.zshrc`, the off-host backup and Vigie keys merged into `~/.config/overlord/overlordd.json`
(`daemon-settings.py`), and Vigie's `init`, seeding (`vigie-seed.py`) and pairing (`vigie-pair.py`). It refuses to run
unless every root is a bind mount, prints one line per change, nothing when all is in place.

## 6. Releases and upgrades

A release's `servers` job (`.github/workflows/release.yml`, after `publish` attached the `overlord` deb) unpacks the
deb's `/opt/overlord` (overlordd's bytes are the apt release's), fetches the private releases the Dockerfile pins
(proxyd, Vigie, omp; sha256-checked), builds `server` and `chrome` with `docker build`, pushes them to private ECR
(eu-west-3: `overlord-server`, `overlord-chrome`) under the tag and `latest` as the AWS role `image-push-overlord`,
signs each digest with `awskms:///alias/overlord-release-signing` (role `overlord-signer`, no transparency log) and
attests its SLSA provenance. Credentials come from the broker's public listener: the job's GitHub OIDC token proves the
workload `overlord-release`, federated to `repo:Les-Sherpas@80389571/overlord@1494274056:environment:release`.

`overlord-stack upgrade <vX.Y.Z|latest>` on the host: `sesame ecr-login ecr-pull-overlord` as the server's workload (the
registry is that role's account, read from STS: no account number is configured anywhere),
pull, `cosign verify --key /etc/overlord/cosign.pub` (refuses an unsigned digest and changes nothing), keep
`images.env` as `images.env.previous`, write the digests, extract `compose.yml`, `up -d`, wait for `/healthz`, then
replace itself with the image's copy. `overlord-stack rollback` restores the previous digests. `overlord-stack keys`
mints the Mimic keys that are missing (overlordd's admin, or issuer with access levels; the sessions' gateway key;
Vigie's) and sets enrolled nodes' instances to gateway, what mimic_hub, session_isolation's `mimic.yml` and vigie did.
`overlord-stack mimic-login [<code>#<state>]` connects a Claude account to the hub with overlordd's key over its network
router (`/control/oauth/start`, `/control/oauth/finish`, then `/v1/models` until 200); the web app's Mimic card and setup
page offer the same sign-in while `GET /api/mimic` says `no-account`. `up` ends by saying which applies.
Off macOS, `doctor --host` and overlordd's start leave out the pins of macOS apps (Mimic.app): the stack's Mimic is its
own service, which the provider check asks.
The host play's timer runs `overlord-stack upgrade latest` nightly, as unattended-upgrades did for the deb. Upgrade now
is the apt server's hand-off (`packaging/linux/overlord-upgrade.sh`'s contract) moved to the host: `overlord-stack up`
makes `/var/lib/overlord-stack-upgrade` (root's, `queue/` overlordd's uid 1000) and writes and enables
`overlord-stack-follow.path`, which starts `overlord-stack-follow.service` (`overlord-stack follow`) when overlordd renames
`queue/request` (`X.Y.Z`) in; `follow` runs `overlord-stack upgrade vX.Y.Z` and writes `last` and `upgrade.log`, which
overlordd reads through its read-only mount of the directory. overlordd reports `UpgradeSource::Stack` when it runs in a
container that sees `queue/`, else `Container` (no Upgrade now).

## 7. Host vs container

The host keeps what a container cannot do for itself or what must outlive the stack (overlord-ansible `stack.yml`):

- Docker Engine from Docker's apt repository (key fingerprint pinned), `daemon.json` `"iptables": false,
  "ip6tables": false`: every service uses the host network, so Docker never writes firewall rules and ufw stays the only
  rule set.
- sshd (keys only), fail2ban, ufw and its hourly check, the persistent journal and auditd, swap and swappiness, the
  timezone (roles/base, sec-host-hardening).
- tailscaled on the host (roles/edge's `tailnet.yml`), Headscale tags and the DNS record. With host networking the
  tailnet interface is simply there for Caddy, the hub's tailnet forward and the backup's rsync; a tailscaled container
  would need NET_ADMIN and /dev/net/tun for the same result, and the tailnet must stay up when the stack is down.
- The `ops`/`bws` shell functions (they name the team's vault servers, kept out of this public repository).
- The service user's SSH keys (`overlord_ssh_identities`) and their quarantine, the backup target (host.env), the
  enrollment password until a passkey exists, Caddy's Route53 credentials, the release key and the sesame workload key.

Everything else is in the image: overlordd and what its sessions run with (git, build-essential, cmake, pkg-config,
libssl-dev, gh, just, bun, node, uv, sops, yq, age, op, bw, omp, zsh with Oh My Zsh), the accounts, the session
isolation, Mimic's hub with rtk-proxy, Vigie, Caddy; Chrome in its own image.

## 8. Proof and measure

- `pr / isolation` runs `docker/server/ci-isolation.sh`: the image built around the pull request's overlord, the stack's
  own compose.yml, the real overlordd and spawner; it checks the container's settings (not privileged, read-only root,
  the three capabilities, no limit), overlordd's and the spawner's capability sets and umask, EACCES for session users
  on every file overlordd made, and the spawner running, signalling and reaping as pool users.
- `docker/server/bench <image>` times a cold `cargo build`, `just test` and a web p50 natively and in the image.

Migration: docs/plans/2026-12-15-server-compose-migration.md.
