# The Overlord server as a compose stack

An Overlord server (overlord-srv and every `overlord_servers` host of overlord-ansible) runs as one docker-compose
project on its Linux host, with no resource cap on anything Overlord runs. It replaces overlord-ansible's server roles
(`overlord`, `mimic_hub`, `vigie`, `tools`, `vaults`, `shell`, `sherpas_apt`, and Caddy in
`edge`); what stays on the host is a small play (§7). Files: `docker/server/` (images, compose, scripts),
`.github/workflows/release.yml` jobs `servers`, `server-arm64` and `server-index` and `scripts/ci/linux-server-image.sh` (publishing). The Mac/Colima stack (root `docker-compose.yml`, `docker/mem-guard`,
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
- **Same paths, same ids.** State, workspaces, worktrees and caches keep their host paths, so every stored path stays
  valid; every account has a fixed id in the image (§3) and the host's files carry those ids.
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
| `setup` (one-shot, first) | root | CHOWN, DAC_OVERRIDE, FOWNER, SETUID, SETGID | – | every root below: owners, modes |
| `mimic` | mimic | SETUID, SETGID (none) | 127.0.0.1:8080 | /var/lib/mimic |
| `overlord` | overlord | SETUID, SETGID (none) | 127.0.0.1:7380 | /var/lib/overlord; /run/overlord-chrome |
| `vigie` (profile) | overlord | SETUID, SETGID (none) | 127.0.0.1:8790 | ~overlord/.local/state/vigie, ~overlord/.config/vigie |
| `chrome` (profile) | overlord-chrome | SETUID, SETGID (none) | /run/overlord-chrome/cdp.sock only | /var/lib/overlord-chrome, /run/overlord-chrome |
| `caddy` (profile `edge`) | caddy | SETUID, SETGID, NET_BIND_SERVICE (the last) | :443 | /var/lib/caddy |

Order: `setup` completed → `mimic` → `overlord` → the profiles. `restart: unless-stopped`; logs go to the host's journal.

Why setpriv and not `user:`: each entrypoint starts as root, and the entrypoint needs CAP_SETUID/SETGID to drop to the
service's own user. The `overlord` role execs `setpriv --reuid overlord --regid overlord --init-groups --inh-caps -all
--ambient-caps -all --no-new-privs`: overlordd holds no capability. overlordd and every session it starts run as
`overlord`; overlordd starts each session directly, with its own `TMPDIR` under `<state>/session-tmp` (0700).

Chrome (server-chrome-live-view owns the runtime contract, docs/specs/2026-12-15-server-chrome.md): `overlord
__browser-host` runs Chrome on a pipe and serves CDP on `/run/overlord-chrome/cdp.sock` (0660 overlord-chrome:overlord-cdp
in a 0750 directory); `overlord` (so overlordd and its sessions) is in overlord-cdp; no TCP port. `shm_size: 2g`.

## 3. Accounts (fixed in the image)

| Name | uid | Primary group (gid) | Supplementary | Home |
|---|---|---|---|---|
| overlord | 1000 | overlord (1000) | overlord-cdp | /var/lib/overlord |
| overlord-chrome | 2200 | overlord-cdp (2201) | – | /var/lib/overlord-chrome |
| mimic | 2300 | mimic (2300) | – | /var/lib/mimic |
| caddy | 2400 | caddy (2400) | – | /var/lib/caddy |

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
| /var/lib/overlord | overlordd's home and state (sessions' `TMPDIR`s under `session-tmp/`) | overlord |
| /var/lib/mimic | the hub (HOME; MIMIC_HOME=/var/lib/mimic/state) | mimic 0750 |
| /var/lib/overlord-chrome, /run/overlord-chrome | Chrome's profile, its socket dir | overlord-chrome, 0700 / 0750 |
| /var/lib/overlord-tmp | every service's /tmp and overlordd's /var/tmp | root 1777 |
| /var/lib/caddy | certificates | caddy 0700 |

## 5. `setup`, at every `up`

`docker/server/setup` does to the data what the roles did at every apply: the 0700 directories and 0600 secrets of
roles base and overlord, the services' directories, `~overlord/.zshrc`, the off-host backup and Vigie keys merged into
`~/.config/overlord/overlordd.json` (`daemon-settings.py`), and Vigie's `init`, seeding (`vigie-seed.py`) and pairing
(`vigie-pair.py`). It refuses to run unless every root is a bind mount, prints one line per change, nothing when all is
in place.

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
mints the Mimic keys that are missing (overlordd's admin, or issuer with access levels; Vigie's) and sets enrolled
nodes' instances to gateway, what mimic_hub and vigie did. Sessions use overlordd's own key, `<state>/mimic-key`.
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
  "ip6tables": false`: every service uses the host network, so Docker never writes firewall rules.
- sshd (keys only), the persistent journal and auditd, swap and swappiness, the timezone (roles/base,
  sec-host-hardening).
- tailscaled on the host (roles/edge's `tailnet.yml`), Headscale tags and the DNS record. With host networking the
  tailnet interface is simply there for Caddy, the hub's tailnet forward and the backup's rsync; a tailscaled container
  would need NET_ADMIN and /dev/net/tun for the same result, and the tailnet must stay up when the stack is down.
- The `ops`/`bws` shell functions (they name the team's vault servers, kept out of this public repository).
- The service user's SSH keys (`overlord_ssh_identities`) and their quarantine, the backup target (host.env), the
  enrollment password until a passkey exists, Caddy's Route53 credentials, the release key and the sesame workload key.

Everything else is in the image: overlordd and what its sessions run with (git, build-essential, cmake, pkg-config,
libssl-dev, gh, just, bun, node, uv, sops, yq, age, op, bw, omp, aws with session-manager-plugin, sesame (the broker client), the MariaDB client
`mariadb`/`mysql`, zsh with Oh My Zsh), the accounts, Mimic's hub with rtk-proxy, Vigie, Caddy; Chrome in its own image.
A Mac node's container runs the same image, so its sessions have the same tools. Their `sesame` proves the sessions' own
workload, `overlord-sessions-<owner or node name>` (a key overlord-ansible's `overlord_sessions_sesame` or
`overlord-mac-node up` makes, read-only grants only); the host's workload key stays on the host, for `overlord-stack`
and `overlord-mac-node`. Neither has `no-mistakes` (a developer Mac's pre-push tool).

## 8. Proof and measure

- `docker/server/bench <image>` times a cold `cargo build`, `just test` and a web p50 natively and in the image.

Migration: docs/plans/2026-12-15-server-compose-migration.md.

## 9. The Sherpas production database from a session

Read-only, verified 2026-12-21 (`SELECT` on `teacher_nova_request` as `ai@%`). One `with_credentials` call does it all:
it runs on the central (privileged-access spec D6), for a session placed on a node too, in the directory the central
keeps for that session. A node session's own files are not there: give the script in the command or as a `--file`.

1. `unlock_vault 1password`.
2. AWS: assume `arn:aws:iam::226016658082:role/AdminAccessRole` with the caller's own IAM user key and its MFA code
   (`--serial-number arn:aws:iam::226016658082:mfa/1password --token-code`), all three from their 1Password item.
   `ReadOnlyAccessRole` is refused `ssm:StartSession`.
3. Tunnel: `TMPDIR=/tmp aws ssm start-session --target <relay> --document-name sherpas-runmate-db-relay-tunnel
   --parameters localPortNumber=<port> &`, the relay being the running instance tagged `Name=sherpas-runmate-db-relay`
   (sherpas-infrastructure `environments/aws/runmate`); its document fixes the target to sherpas-prod:3306. `TMPDIR=/tmp`:
   under a session's own `TMPDIR` the plugin's socket path is too long (`bind: invalid argument`). Wait for its
   `Waiting for connections...` line.
4. Query: `mysql --defaults-extra-file="$MYCNF" -h 127.0.0.1 -P <port> sherpas -e '<SELECT …>'`, `MYCNF` a `--file`
   `[client]` / `user={{op://Tech/DB - Sherpas - Prod (RO)/username}}` / `password={{…/password}}` (account `ai`,
   `SELECT` only); then kill the tunnel.

The Tech Admin item `sherpas-prod — foreman (read-only, via SSM)` is refused through today's relay
(`ERROR 1045 … 'foreman'@'172.31.10.101'`): its account is pinned to an older relay's address.
