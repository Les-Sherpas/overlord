# A Mac node as a Linux container, and no macOS build

A Mac that is an Overlord node (loup-laptop, anna-laptop, sebastien-laptop) runs the node daemon as the Linux release
inside Docker (OrbStack on the Mac), from the same signed `overlord-server` image the servers run, as its native arm64
build (the image is multi-arch; servers keep amd64). The one native piece
left on the Mac is a socket-activated helper for what only macOS can do: Touch ID, the Secure Enclave (through age-plugin-se) and an AppKit
dialog. Once every Mac node runs this way, the release stops building, signing and notarising anything for macOS.

Files: `docker/mac-node/` (compose file, `overlord-mac-node` host script), `packaging/mac-node/` (the helper: a bash
wrapper, its Swift source, its LaunchAgent), `crates/overlord/src/node/node_vault/platform.rs` (the helper over a
socket). Runbook: `docs/plans/2026-12-15-mac-node-compose-runbook.md`.

## 1. What is macOS-only today, and where it goes

| Today (native node, macOS build) | After |
| --- | --- |
| `overlord-vault-helper` (Swift, Developer ID-signed in the release): `check`, `approve` (Touch ID, then the master password from the login Keychain), `ask`, `store`, `confirm` | The same Swift source, reduced to `ask` and `confirm` (the vault's Keychain path is gone), compiled **on the Mac** by the helper's wrapper on first use (`swiftc`, Xcode Command Line Tools), reached from the container over a Unix socket launchd owns (§2) |
| 1Password/Bitwarden grants: `op`/`bw` signed in with the master password, keepalive (#173) | The vault node's container (`vault`, its own account and volume): workspace-wide windows opened by the helper's `unlock` (the master password sealed to a Touch ID key, `overlord-mac-node vault setup`); the node container holds no vault |
| `node_exec` and its Touch ID confirm (`local_approval`) | Runs in the container (Linux), the confirm drawn by the helper's `confirm`; the Mac's files are there at their own paths (§3) |
| Approved machine changes (`node_ask_approval`), `sudo` through an `osascript` askpass (`approval::PasswordPrompt`) | **Gone on a container node**: no `sudo`, and a change to the container is not a change to the Mac. The node answers `op_failed`, as any node without a password prompt does today |
| Sessions `--on <mac>`: omp, the user's files, Touch ID | Sessions run in the container; only the replica home is bind-mounted, at its own path (§3), and confirms go through the helper |
| Sesame step-up through Secretive's agent socket | The socket bind-mounted into the container (OrbStack forwards host Unix sockets: **disproved for launchd's helper socket**, §2; unproven for Secretive's); `SESAME_STEP_UP_AGENT=/run/secretive/socket.ssh` |
| `ssh`/`git` with the Mac's agent | OrbStack's `/run/host-services/ssh-auth.sock` |
| Mimic hub through the Mac's userspace tailscaled (SOCKS5 127.0.0.1:1057, socat forwarder on a lo0 alias) | A `hub-forward` service in the node's network namespace: socat 1.8 on 127.0.0.1:<hub port> → SOCKS5 `host.docker.internal:1057`. The Mac's tailscaled job stays; the lo0 alias and the Mac's socat go. A Mac on the tailnet itself (Tailscale.app, a TUN tailscaled): `OVERLORD_NODE_HUB_ROUTE=direct`, no forwarder (§3) |
| Self-upgrade: `Install::Opt` darwin-arm64 tarball, the upgrade LaunchAgent, Overlord.app, the cask, first install (#181, #182) | The node still follows its central (§4): `Install::Container` hands the central's release to the Mac's follow job, which runs `overlord-mac-node upgrade v<X.Y.Z>` (ECR login through the broker, cosign verify, digest pin, `up -d`, as `overlord-stack` does on a server) |
| `cfg(target_os = "macos")` in `doctor/host.rs`, `processes/loop_.rs` (host sampler), `terminal` (zsh default), `upgrade/release.rs` (Keychain token), `upgrade/source.rs`, `node/follow.rs`, `node/approval.rs`, `local_approval.rs`, `platform.rs` | Deleted with the macOS build (§6, second pull request) |
| `crates/overlord-app` (Overlord.app's executable), `packaging/macos/`, `packaging/homebrew/`, `packaging/release/{developer-id-sign,notarize,vault-helper}.sh`, `scripts/ci/macos-*`, release jobs `macos` and `tap`, publish's macOS files, `scripts/gha-trust.test.ts`'s notarise checks, pr.yml's macOS type-check (#192) | Deleted (§6) |

## 2. The helper

One LaunchAgent, `io.spare-cycles.overlord.mac-helper`, in the user's GUI session (so it can draw Touch ID and
dialogs, as the native node's helper did from its LaunchAgent). launchd owns a loopback TCP port,
`127.0.0.1:47821` (`OVERLORD_NODE_HELPER_PORT`), with `inetdCompatibility`: each connection starts
`overlord-mac-helper` with the connection as stdin and stdout. Nothing runs between requests.

**Why TCP, and why a token.** A Unix socket in a bind-mounted Mac directory (the first design) refuses connections
inside the container (`ECONNREFUSED`): OrbStack forwards no Mac Unix socket but its own agent sockets, whatever the
mount. The container reaches the Mac only over `host.docker.internal`, so the Mac listens on its loopback and the
compose service `helper-bridge` (socat, in the node's pod) relays a Unix socket in the volume `helper-run`
(`/run/overlord-mac-helper/helper.sock`, which the node dials) to that port. A loopback port has none of the 0600
socket's access control: any local process of any user, and any OrbStack container (agents' sandboxes included), can
open it, and a vault `unlock` returns a provider's master password to whoever asked. So every request carries a token:
64 hex digits in `~/.config/overlord-mac-node/helper.token` (0600 in a 0700 directory, written once by `install` or
`up`), mounted read-only into the `node` container alone (`/etc/overlord-mac-helper.token`, never into
`helper-bridge`, which relays bytes). The wrapper compares the SHA-256 of the given and the stored token before it
reads anything else or runs anything; a request without it is refused with 64 and draws no prompt. The trust boundary
is the node container's `overlord` user, as it was with the in-container socket.

Wire (version 2), one request per connection:

```
request:  overlord-mac-helper/2\n <token>\n <argc>\n <arg base64>\n … then the subcommand's stdin, to EOF (the node shuts its write side)
response: <exit code>\n <stdout base64>\n <stderr base64>\n
```

Two tokens, each with its row of subcommands (the vault's biometric unlock design §4): the node token
(`helper.token`, which the node container's sessions can read) may call `ask` and `confirm`; the vault token (`vault.token`, mounted into the vault node alone, named by
`OVERLORD_MAC_HELPER_VAULT_TOKEN_FILE`) may call `ask`, `approve-create`, `capabilities`, `keygen`, `seal`, `unlock`,
`forget`, `host-exec`, `host-exec-lock`. `ask`, `confirm` and `approve-create` are the Swift helper's (`confirm` and
`approve-create` draw ONE window: the text from stdin, scrollable and never cut, then the Touch ID icon beside Deny and
Approve, an `LAAuthenticationView` of LocalAuthenticationEmbeddedUI, macOS 12+, on the context Approve evaluates, so
macOS draws no sheet of its own and the icon turns into a checkmark in place; without that framework, and for a
`confirm` on a Mac without Touch ID, the dialog is an alert followed by the system's sheet, with the same exit codes.
`approve-create`: a vault item's creation, approved with a fresh Touch ID evaluation, biometrics only (no Mac password
fallback); on the vault token's row alone, since the node's sessions can read the node token; `capabilities`
answers `"create":true` so the vault node advertises it); the vault's are `overlord-mac-vault`'s (age and age-plugin-se, a Secure Enclave key with
current-biometry access control, one identity and one sealed file per provider; the header of that script is their
contract, exit codes included); `host-exec` and `host-exec-lock` are `overlord-mac-host-exec`'s (§2a). The wrapper refuses a subcommand off the token's row, any unknown one, more than 16
arguments, a bad magic line, a wrong token, and every request while both token files hold the same token. Secrets
travel only in the stdin and stdout parts, never in arguments, never on disk: the wrapper pipes the helper's stdout
straight to `base64`.

The wrapper compiles `overlord-mac-helper.swift` with `swiftc` into
`~/Library/Caches/overlord-mac-helper/<sha256 of the source>/overlord-mac-helper` the first time it meets that source
(a temp file then `mv`, so two first requests do not race), signs it ad hoc with the fixed identifier
`io.spare-cycles.overlord.mac-helper`, and execs that binary from then on.

Why compiled Swift and not a script: Touch ID needs LocalAuthentication;
AppleScript's `with administrator privileges` lost its Touch ID prompt in macOS 14 (it asks for the password only). The
Swift source is the one the release signs today, so its behaviour is proven; compiling it on the Mac takes no signing
identity and no release artifact. No 1Password desktop-app integration is used: `op` still signs in with the master
password (`OP_BIOMETRIC_UNLOCK_ENABLED=false`), which the helper hands over after Touch ID.

The node reaches the helper when `OVERLORD_NODE_HELPER_SOCKET` names the socket (`platform::for_node`,
`local_approval::for_node`), on any OS: the transport changes, the platform trait and its callers do not.

### 2a. Commands on macOS itself (`host-exec`)

The central's main session (and the user's shell) runs one command on the Mac itself, as the user, outside every
container: `node_host_exec` (`overlord node host-exec <vault node> --argv … [--cwd] [--timeout-s]`) → the vault node's
uplink (`host_exec` frame) → the vault token → `overlord-mac-host-exec`. Use it for what only macOS does (`brew`,
`sw_vers`, `ssh`/`ssh-copy-id` through the user's own agent or Secretive, a file outside a node's replica); `node_exec`
stays inside a node's Linux container.

- **Who.** The access table (`Main`) and the verb itself (`require_main_or_user`) refuse every other session, workers
  and sessions placed on a node alike. Only the vault node holds `vault.token`, and it runs no session; the node
  container (whose sessions read `helper.token`) cannot call `host-exec`: the wrapper refuses it off the node token's
  row, and the node container never mounts `vault.token` (`scripts/mac-node.test.ts` holds both).
- **How the Mac confirms.** The workspace setting `nodes.host-exec` (Settings → Security, the user's alone): `ask`
  (default: a dialog with the exact argv, one argument a line, then Touch ID, each time), `grant-30m` (one Touch ID
  opens a 30-minute window; `node_host_exec_lock` closes it), `never-ask` (no prompt: a compromised central then runs
  code as the user on the Mac), `off` (refused on the central before anything is sent). The Mac's own floor
  `OVERLORD_MAC_HOST_EXEC` in `~/.config/overlord-mac-node/config` (same words; unset is `never-ask`, an unknown word
  `off`) wins when stricter. Denied, or no answer within 120 s: refused, nothing ran.
- **Running.** argv on stdin, NUL-terminated, never through a shell string; the user's login shell (`-l`, so
  Homebrew's PATH) execs it in `--cwd` (default home), stdin `/dev/null`, its own process group stopped at
  `--timeout-s` (1 to 600 s; exit 124). The first 128 KiB of each stream come back.
- **Advertised.** The vault node advertises `host-exec` only when its helper's `capabilities` reports a floor other than
  `off` (a helper without `overlord-mac-host-exec` reports none, which is `off`).
- **Audited.** Each call is a `web_audit` row `node.host_exec` (`node.host_exec_lock`): who, the node, the argv, its
  cwd and timeout, the mode asked and applied, the exit code or the refusal; never the output.

## 3. The node container

`docker/mac-node/compose.yml`, project `overlord-node`, run by `overlord-mac-node` from
`~/.local/share/overlord-mac-node` (compose.yml and the host script come out of the verified image, as on a server):

- `node`: the `overlord-server` image, entrypoint role `overlord` with `--node` (sessions run as `overlord`, as the
  native node's ran as the user). Default bridge network (OrbStack's host network
  is the VM's, not the Mac's). `cap_drop: [ALL]` plus the entrypoint's `SETUID, SETGID`, `no-new-privileges`,
  no limit (OrbStack's VM size is the cap).
- Mounts: the named volume `node-home` at `/var/lib/overlord` (state, identity, `op`'s and omp's config, cargo and bun
  caches, and the sessions' `HOME`: on the VM's disk); of the Mac's home, **only the replica home**
  (`OVERLORD_NODE_HOME`: `~/.overlord/home`, or the host's `overlord_node_replica_home`), read-write at its own path,
  so a session's files are the Mac's files. `overlord-mac-node up` refuses a replica home that is the home, is outside
  it, or holds or sits in `~/.config`, `~/.local/{bin,share/overlord-mac-node,state/overlord-mac-node}`, `~/Library`,
  `~/.orbstack`, `~/.ssh` or `~/.omp` (symlinks resolved). Also mounted: the helper socket at
  `/run/overlord-mac-helper/helper.sock` (made by `helper-bridge`, §2) and the one file `helper.token`; the upgrade
  directory read-only with its `queue/` read-write; Secretive's socket at `/run/secretive/socket.ssh`. Nothing else of
  the home is visible to the node: not the user's dotfiles, `~/.ssh`, `~/.gitconfig`, repositories outside the replica
  home, hooks, other tools' config, the helper's vault token and directory, nor this node's own compose.yml, config,
  LaunchAgents and scripts. There is no Mac SSH agent in the container. Sessions get their own `~/.ssh/config`,
  `known_hosts`, ed25519 keys and `~/.gitconfig` in the volume, written by `overlord-mac-node node-home` (at each `up`)
  from `~/.config/overlord-mac-node/node-home/` (`ssh_config`, `known_hosts`, `gitconfig`, `ssh-keys`), which the
  overlord_node play fills; each key is made once in the volume and its public half printed for the destination to
  authorize. `relay-forward` mounts only `~/.omp/browser-relay/endpoints`, read-only.

  What a node command (`node_exec`, a session) cannot do, one test each (`scripts/mac-node.test.ts`): change what the
  container mounts (compose.yml, config, plists and the upgrade directory outside `queue/` are not mounted); make the
  follow job apply anything but a release newer than the pinned one that `pull` verified with the pinned cosign key;
  reach the helper's privileged subcommands (the node token calls only `ask` and `confirm`;
  the vault token is mounted into the vault node alone). Remaining trust: whoever can publish a release signed with the
  pinned key can change the mounts.
- `hub-forward`: `network_mode: service:node`, socat to the hub through the Mac's proxy; `extra_hosts` points the
  hub's name at 127.0.0.1. The hub's host and port come from the identity's `mimic_url`, written to `node.env` by
  `overlord-mac-node join`. A Mac on the tailnet itself (Tailscale.app, a TUN tailscaled) sets
  `OVERLORD_NODE_HUB_ROUTE=direct`: `extra_hosts` points the hub's name at the address the Mac's resolver gives it
  (MagicDNS, `HUB_ADDR` in `node.env`, resolved again at each `up`), and `up` scales `hub-forward` to 0. The default
  `HUB_ADDR` is 127.0.0.1, so a `node.env` from an earlier `overlord-mac-node` keeps the proxy path through an upgrade.

The image gains `socat` (trixie's 1.8, SOCKS5 with DOMAINNAME) and `/usr/local/share/overlord-mac-node/` (compose.yml,
the host script, the helper's three files).

## 4. Upgrades and image access

The images are in private ECR. `overlord-mac-node` logs in as a broker workload of its own,
`overlord-node-<name>` (`allow: aws: ecr-pull-overlord`), with a key at `~/.config/overlord-mac-node/sesame.key`, the
same way `overlord-stack` does on a server; it verifies the image with cosign against the release key
(`cosign.pub`, overlord-ansible `roles/stack/files/`). `upgrade <tag>` pulls, verifies, pins the digest, `up -d`,
replaces its own script, compose file and helper files with the image's copies, and `rollback` goes back one.

The node follows its central as every node does (`node/follow.rs`): the central sends its release after each `hello`,
and a newer one is moved to. In a container whose Mac shares an upgrade directory (`OVERLORD_NODE_UPGRADE_DIR`,
`~/.local/state/overlord-mac-node/upgrade` on the Mac), `Install::Container` hands the version to the Mac's job
(`UpgradeJob::MacNode`, the apt unit's file contract: `queue/request`, `last`, `upgrade.log`): the LaunchAgent
`io.spare-cycles.overlord.mac-node.follow` (`QueueDirectories`, plus a 30 s interval) runs `overlord-mac-node follow`,
which takes the request and runs `upgrade v<X.Y.Z>`; the new container reads the move's marker from the state volume
and reports the arrival, a failed run is reported to the central from the old release. A downgrade is refused and
names `overlord-mac-node rollback`.

The multi-arch image: release.yml builds the `overlord` deb for arm64 natively on `ubuntu-24.04-arm` beside the amd64
one, and the Dockerfile pins every input for both architectures. The arm64 server image is built natively on
`ubuntu-24.04-arm` too, in the `release` environment (job `server-arm64`), which fetches its own private inputs with
sesame tokens (the sesame v0.1.13 client image is multi-arch) and pushes by digest itself: Les-Sherpas/overlord is
public, so no private file or image ever travels as a run artifact. The job `server-index` then assembles the
`v<X.Y.Z>`/`latest` index and signs and attests its digest (and each platform manifest's); the release's IMAGES asset
lists the index digest. The chrome image stays amd64.

## 5. Migration (per Mac, the native node untouched until the switch)

1. Trial: the container node enrolls under a second name (`loup-laptop-docker`) beside the native `loup-laptop`; both
   run. Prove a Touch ID 1Password grant, a `node exec` needing the confirm, a session `--on loup-laptop-docker`, a
   sesame step-up.
2. Switch, with no session placed on the native node: overlord-ansible `overlord_node_state: absent` with
   `overlord_node_revoke: true` for the Mac (its play removes the launchd jobs, the tarball, the lo0 alias, the
   forwarder, and revokes `loup-laptop`), then `overlord-mac-node rejoin loup-laptop <code>` (revoke the trial name,
   forget its identity, join under the old name).
3. The vault: `overlord-mac-node vault setup <code>` (§2's vault token, the vault node's join, its accounts).

## 6. Two releases

1. This pull request: the helper, the socket transport, the follow job, the compose stack, the image's additions, the
   arm64 deb and pins, the runbook. The macOS build still ships; nothing changes for a native node. A second pull
   request adds the arm64 image and the index once sesame's multi-arch client is released; the trial (§5) starts after
   the release that carries it.
2. A later pull request, merged only after a release carrying the first shipped **and** every Mac node (loup-laptop,
   anna-laptop, sebastien-laptop) switched: deletes everything in the last rows of §1's table, and the cask from
   Les-Sherpas/homebrew-tap. A native node left then stays on its last release: it can no longer upgrade.

## 7. What gets worse

- OrbStack (or Docker) must be running for the node to be up; its VM's memory and CPU settings bound the sessions.
- The release builds twice as much on Linux (an arm64 deb and image beside the amd64 ones), on GitHub's arm runners.
- Replicas live on the Mac's disk through VirtioFS (§3), so a build in a worktree is slower than on the VM's disk; the
  caches are on the volume.
- Approved machine changes on the Mac (`brew`, `sudo` from a node session) no longer exist; only the main session's
  `node_host_exec` (§2a) reaches macOS.
- The helper's first request after an install or a change of its source compiles it (a few seconds); the Touch ID sheet
  names `overlord-mac-helper` instead of `overlord-vault-helper`.
- `node exec` runs Linux: `sw_vers` and macOS tools are gone from its read-only allowlist's reach (the main session's
  `node_host_exec` runs them on macOS, §2a); `ansible-playbook` runs as `uvx --from ansible-core ansible-playbook`.
- Upgrades need OrbStack, the Mac's follow job and the broker (through the Mac's tailnet proxy, or the tailnet itself
  on a direct Mac); a Mac asleep when the central upgrades catches up on its next connection.
- A direct Mac reads the hub's address at each `up` (an upgrade is one): run `overlord-mac-node up` after the hub's
  tailnet address changes.
- The Secretive socket and the 1Password agent's live in app containers; OrbStack documents that the 1Password agent's
  socket does not forward. If Secretive's does not either, the fix is a second LaunchAgent bridging it with
  `nc -U` (macOS's own), on the same pattern as the helper.
