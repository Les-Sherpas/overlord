# Moving loup-laptop from the native node to the container node

Exact commands, run by Loup on the Mac (`loup-laptop`), unless a line says otherwise. Design:
docs/specs/2026-12-15-mac-node-compose.md. The native node keeps running until step (f); the trial in (d) and (e) runs
beside it under the name `loup-laptop-docker`. Nothing here has run on a real Mac yet: **every step is unproven**;
the points most likely to need a change are marked **UNPROVEN** where they come.

`$CENTRAL` is Loup's central URL (`https://<overlord_fqdn of host loup>`), `$S` is
`ssh -i ~/.ssh/overlord-ansible/loup root@78.46.139.47`, `TAG=vX.Y.Z` is a release whose `release / server-index` job
published the multi-arch `overlord-server` image (linux/amd64 + linux/arm64; its index digest is the `overlord-server@`
line of the release's IMAGES asset) and whose version the central runs.

## (a) Preconditions

```bash
open -a OrbStack; docker info --format '{{.Architecture}} {{.OperatingSystem}}'   # aarch64 OrbStack: running
xcrun --find swiftc && codesign --help 2>&1 | head -1                              # Xcode Command Line Tools: xcode-select --install
command -v cosign sesame || brew install cosign                                   # sesame: the team's pinned binary, as on the servers
curl -fsS --socks5-hostname 127.0.0.1:1057 -o /dev/null -w '%{http_code}\n' http://<hub host>:8080/healthz   # the userspace tailscaled's proxy: 200
launchctl list | grep -E 'overlord|tailscaled'                                      # native node + tailscaled job still loaded
```

The cosign public key is the release's (`overlord-ansible/roles/stack/files/cosign.pub`):

```bash
mkdir -p ~/.config/overlord-mac-node && chmod 700 ~/.config/overlord-mac-node
cp <overlord-ansible checkout>/roles/stack/files/cosign.pub ~/.config/overlord-mac-node/cosign.pub
```

## (b) The broker workload `overlord-node-loup-laptop`

```bash
sesame keygen --out ~/.config/overlord-mac-node/sesame.key   # prints the public half: ed25519:…
chmod 600 ~/.config/overlord-mac-node/sesame.key
```

(Check `sesame keygen --help` for the exact flag: the servers' play generates `/etc/overlord/sesame.key` the same way.)
Open a sherpas-infrastructure pull request, in the same registry file as the servers' `overlord-server-loup`
(docs/plans/2026-12-15-server-compose-migration.md step 3), and apply it:

```yaml
  - name: overlord-node-loup-laptop
    kind: workload
    federation:
      - key: { public_key: "ed25519:<printed above>" }
    allow:
      - aws: { role: ecr-pull-overlord }
```

The config file the script reads (`SESAME_PROXY`: only if the Mac reaches the broker through the tailnet proxy
**UNPROVEN**: leave it out if `sesame.sherpas.com` answers directly):

```bash
cat > ~/.config/overlord-mac-node/config <<EOF
OVERLORD_NODE_NAME=loup-laptop
OVERLORD_NODE_CENTRAL=$CENTRAL
SESAME_URL=https://sesame.sherpas.com
SESAME_PROXY=socks5h://127.0.0.1:1057
OVERLORD_NODE_SOCKS_PORT=1057
OVERLORD_NODE_REPLICA_HOME=~/.overlord/home
EOF
SESAME_URL=https://sesame.sherpas.com SESAME_AUTH=key:overlord-node-loup-laptop:$HOME/.config/overlord-mac-node/sesame.key \
  HTTPS_PROXY=socks5h://127.0.0.1:1057 sesame whoami
```

`OVERLORD_NODE_REPLICA_HOME` is where the native node keeps its replicas (loup-laptop's host_vars set no
`overlord_node_replica_home`, so the daemon's default `~/.overlord/home`, where the Railway pilot's folder is): it must
be a directory of its own under `$HOME` (never `$HOME`, `~/.config`, `~/Library`, `~/.ssh`): it is the only Mac path the container sees read-write.

## (c) Bootstrap: the first image, by hand

Only the first script comes out of the image by hand; from then on `overlord-mac-node pull` verifies and replaces it.

```bash
export SESAME_URL=https://sesame.sherpas.com SESAME_AUTH=key:overlord-node-loup-laptop:$HOME/.config/overlord-mac-node/sesame.key HTTPS_PROXY=socks5h://127.0.0.1:1057
creds=$(sesame aws ecr-pull-overlord --duration 900 --export)
reg=$(eval "$creds"; printf 'user = "%s:%s"\nheader = "x-amz-security-token: %s"\n' "$AWS_ACCESS_KEY_ID" "$AWS_SECRET_ACCESS_KEY" "$AWS_SESSION_TOKEN" \
  | curl -fsS -K - --aws-sigv4 aws:amz:eu-west-3:sts --data 'Action=GetCallerIdentity&Version=2011-06-15' https://sts.eu-west-3.amazonaws.com/ \
  | sed -n 's:.*<Account>\([0-9]\{12\}\)</Account>.*:\1:p').dkr.ecr.eu-west-3.amazonaws.com
sesame ecr-login ecr-pull-overlord --password-only | docker login --username AWS --password-stdin "$reg"
docker pull "$reg/overlord-server:$TAG"
digest=$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$reg/overlord-server:$TAG" | grep -m1 "^$reg/overlord-server@")
cosign verify --key ~/.config/overlord-mac-node/cosign.pub --insecure-ignore-tlog=true "$digest"   # must print the signature; stop if not
mkdir -p ~/.local/share/overlord-mac-node
docker run --rm --entrypoint cat "$digest" /usr/local/share/overlord-mac-node/overlord-mac-node > ~/.local/share/overlord-mac-node/overlord-mac-node
chmod 755 ~/.local/share/overlord-mac-node/overlord-mac-node
~/.local/share/overlord-mac-node/overlord-mac-node pull "$TAG"     # logs in, verifies, pins images.env, extracts compose.yml + helper files
~/.local/share/overlord-mac-node/overlord-mac-node install         # the two LaunchAgents; links ~/.local/bin/overlord-mac-node
```

Check: `launchctl print gui/$(id -u)/io.spare-cycles.overlord.mac-helper | grep -E 'state|sockets'`, `nc -z 127.0.0.1
47821`, and the wire by hand (the first request compiles the Swift, a few seconds; `check` answers 0 with Touch ID, 4
without; a wrong token answers 64):

```bash
printf 'overlord-mac-helper/2\n%s\n1\n%s\n' "$(cat ~/.config/overlord-mac-node/helper.token)" "$(printf check | base64)" | nc 127.0.0.1 47821 | head -1
```

**UNPROVEN**: `docker cp "$id:/usr/local/share/overlord-mac-node" -` (a directory out of the image, extracted into
`$share/.stage.*`); the arm64 pull selecting the arm64 manifest of the index; `swiftc` working from a launchd
inetd job's environment (PATH is set in the plist; `xcrun` needs no tty).

## (d) Trial enrollment as `loup-laptop-docker`

On the central (what overlord-ansible's `enroll.yml` runs), the code is valid 15 minutes and single use:

```bash
$S 'state=$(sed -n "s/^OVERLORD_STATE_DIR=//p" /etc/overlord/overlord.env); /usr/local/sbin/overlord-stack compose exec -T overlord sh -c \
  '"'"'OVERLORD_URL=http://127.0.0.1:7380 OVERLORD_TOKEN=$(cat "$1/api-token") exec /opt/overlord/bin/overlord node enroll "$2"'"'"' sh "$state" loup-laptop-docker'
```

Then on the Mac (the node's name is the one the code was issued for; the broker workload stays `overlord-node-loup-laptop`):

```bash
overlord-mac-node join "$CENTRAL" <code>      # one-off container as `overlord`: node join; hub from mimic_url into node.env; up -d
overlord-mac-node status
overlord-mac-node logs --tail 50 node hub-forward
```

A Mac on the tailnet itself (Tailscale.app or a TUN tailscaled, MagicDNS on; no SOCKS5 proxy): add
`OVERLORD_NODE_HUB_ROUTE=direct` to `~/.config/overlord-mac-node/config` before `join`. `hub-forward` is then not
started (`logs node hub-forward` shows nothing); check the hub from the node instead:
`docker compose -p overlord-node exec -T node curl -fsS -o /dev/null -w '%{http_code}\n' http://<hub host>:8080/healthz`
(200), and `HUB_ADDR` in `~/.local/share/overlord-mac-node/node.env` is the hub's tailnet address.

The vault is set up by one command, `overlord-mac-node vault setup <code>` (the code from `overlord node enroll
<name>-vault`): it joins the vault node, adds the 1Password and Bitwarden accounts itself, and seals each master
password to a Touch ID key once `op`/`bw` accepted it. Each provider asks in one helper window on the Mac: 1Password's
Secret Key and master password together, Bitwarden's master password, then its two-step code in a second window only
when the server asks for one. Paste works in every field. The tool pipes them to `op`/`bw` in the vault node's container
(environment and stdin, never a command line). Nobody runs `op` by hand.

**UNPROVEN**: the node's `hub-forward` reaching the hub (socat 1.8 `SOCKS5-CONNECT` through `host.docker.internal:1057`: OrbStack's
`host.docker.internal` must reach the Mac's loopback listener of a userspace tailscaled; if tailscaled listens only on
`127.0.0.1`, OrbStack's gateway cannot reach it and the proxy needs `--socks5-server=0.0.0.0:1057` or a `localhost`
alias, which is a change to the tailscaled job).

## (e) Proofs, one by one

Run by the main session on the central (its `overlord` verbs; the session tools of the same names work too), Loup at
the Mac for each Touch ID, each with its expected result:

1. `overlord node list` shows `loup-laptop-docker` enrolled and online.
2. A Touch ID unlock. After `overlord-mac-node vault setup <code>`, the vault node (`loup-laptop-vault`) advertises
   `vault:1password` and `authenticate:biometric`; `overlord vault unlock --vault 1password --duration-s 1800 --reason
   "mac-node trial"` waits for Touch ID on the Mac (the sheet names `overlord-mac-helper`) and prints the window;
   `overlord credential search GitHub` lists the item's refs; `overlord credential run --command 'test -n "$T" && echo
   filled' --env T=op://Private/GitHub/password` prints `filled`; `overlord vault lock --vault 1password` closes it.
3. A node exec needing the confirm: `overlord node exec loup-laptop-docker --argv ls --argv /` (not on the read-only
   list) draws the confirm dialog on the Mac; Approve, then Touch ID; `exit_code` 0 and the listing come back. Deny
   once too: nothing runs, the answer says denied.
4. A session on the node: `overlord node spawn loup-laptop-docker mac-node-trial --prompt "run pwd and ls, then stop"`;
   `overlord node sessions` lists it running; its folder is the Mac's own, under the replica home from (b)
   (`ls ~/.overlord/home/folders/mac-node-trial` on the Mac); `overlord node stop mac-node-trial` ends it.
5. A sesame step-up from inside the container, as the Railway pilot ran it on the Mac:
   `mc exec -u overlord -e HOME=/var/lib/overlord node sh -c 'SSH_AUTH_SOCK=$SESAME_STEP_UP_AGENT ssh-add -l'` lists the
   Secretive key (`SHA256:LAsDWw2F…`), and `ssh-keygen -Y sign` with it prompts Touch ID in Secretive. A
   `sesame mint … --break-glass` from a node session needs a linux-arm64 `sesame` client in the image, which Les-Sherpas/sesame
   does not publish yet (follow-up); until then the step-up runs on the Mac. If the container reports no agent at
   `/run/secretive/socket.ssh` (**UNPROVEN**: OrbStack may not forward a socket inside an app container), bridge it with a
   socket-activated agent and point the config at the bridge:

   ```bash
   cat > ~/Library/LaunchAgents/io.spare-cycles.overlord.secretive-bridge.plist <<EOF
   <?xml version="1.0" encoding="UTF-8"?>
   <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
   <plist version="1.0"><dict>
     <key>Label</key><string>io.spare-cycles.overlord.secretive-bridge</string>
     <key>ProgramArguments</key><array><string>/usr/bin/nc</string><string>-U</string>
       <string>$HOME/Library/Containers/com.maxgoedjen.Secretive.SecretAgent/Data/socket.ssh</string></array>
     <key>Sockets</key><dict><key>Listeners</key><dict>
       <key>SockPathName</key><string>$HOME/.local/state/overlord-mac-helper/secretive.sock</string>
       <key>SockPathMode</key><integer>384</integer></dict></dict>
     <key>inetdCompatibility</key><dict><key>Wait</key><false/></dict>
   </dict></plist>
   EOF
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/io.spare-cycles.overlord.secretive-bridge.plist
   echo "OVERLORD_NODE_SECRETIVE_SOCKET=$HOME/.local/state/overlord-mac-helper/secretive.sock" >> ~/.config/overlord-mac-node/config
   overlord-mac-node up
   ```
6. A command on macOS itself (spec §2a), once the release carrying `host-exec` runs on the central and the Mac
   (`overlord-mac-node upgrade` brings the helper's `overlord-mac-host-exec`): `overlord node list` shows
   `loup-laptop-vault` advertising `host-exec`; with `nodes.host-exec` at its default `ask`, the main session's
   `overlord node host-exec loup-laptop-vault --argv sw_vers` draws "Run a command on this Mac" with `sw_vers` on the
   Mac; Approve, then Touch ID; `exit_code` 0 and `ProductName: macOS` come back. To forbid it from the Mac whatever the
   central says: `echo OVERLORD_MAC_HOST_EXEC=off >> ~/.config/overlord-mac-node/config` (or `ask`, a floor the
   central's setting cannot loosen); the vault node stops advertising it at its next probe.
7. Version-follow: upgrade the central to the next release (`overlord-stack upgrade vX.Y.Z+1` on overlord-srv, once its
   image exists); within about a minute `overlord node list` shows `loup-laptop-docker` on the new version, and on the Mac
   `cat ~/.local/state/overlord-mac-node/upgrade/last` is `<epoch> X.Y.Z+1 0` and `upgrade.log` has the run.
   **UNPROVEN**: the node writing `queue/request` into the bind-mounted directory as the container's `overlord` user
   (uid 1000) on a Mac-owned directory (VirtioFS maps owners; the directory may need `chmod 777` on `queue/`), and
   launchd's `QueueDirectories` seeing it.

## (f) The switch (the native node leaves, no session placed on it)

```bash
cd <overlord-ansible checkout> && ansible-playbook site.yml --limit loup-laptop \
  -e overlord_node_state=absent -e overlord_node_revoke=true       # removes the launchd jobs, the tarball, lo0 alias, forwarder; revokes loup-laptop
$S 'state=$(sed -n "s/^OVERLORD_STATE_DIR=//p" /etc/overlord/overlord.env); /usr/local/sbin/overlord-stack compose exec -T overlord sh -c \
  '"'"'OVERLORD_URL=http://127.0.0.1:7380 OVERLORD_TOKEN=$(cat "$1/api-token") exec /opt/overlord/bin/overlord node revoke loup-laptop-docker'"'"' sh "$state"'
$S '... overlord node enroll loup-laptop ...'     # the same command as in (d), with the name loup-laptop
overlord-mac-node rejoin loup-laptop <code>       # compose down, forget the identity and hub key, join as loup-laptop, up -d
```

Then `overlord-mac-node vault setup <code>` (above). Check `overlord node list` shows `loup-laptop` online and
repeat proofs 2 to 4. Then merge an overlord-ansible change setting `overlord_node_state: absent` in
`host_vars/loup-laptop/vars.yml`: otherwise the next `site.yml` run reinstalls the native node beside the container.

## (g) Rollback to the native node

```bash
overlord-mac-node uninstall                        # unloads both LaunchAgents, compose down; the volume stays
# on the central: revoke the container's node, enroll the native one again
$S '... overlord node revoke loup-laptop ...'      # then `overlord node enroll loup-laptop`, as in (d)
cd <overlord-ansible checkout> && ansible-playbook site.yml --limit loup-laptop   # overlord_node_state: present (default), enrolls with the new code
```

Before step (f) the native node is untouched, so rollback of the trial is `overlord-mac-node uninstall` plus
`overlord node revoke loup-laptop-docker` on the central. The container node's data is the Docker volume
`overlord-node-home` (`docker volume rm overlord-node-home` discards it).

## (h) Loup's own Chrome, driven by the node's sessions (omp's browser relay)

Sessions on the node drive Loup's everyday Chrome, signed-in profile included, through omp's relay: the omp extension in
that Chrome, its native host on the Mac, `browser.open({ app: "relay" })` and `browser.targets()` in the session.

How it fits together: Chrome starts omp's native host, which serves the relay on `127.0.0.1` and a port the OS picks
and records it as the file `~/.omp/browser-relay/endpoints/<pid>-<port>`. Compose's `relay-forward` service (node's network namespace,
only that directory of the Mac's home, read-only) listens on the fixed `127.0.0.1:47824` (`OVERLORD_NODE_RELAY_PORT` in `node.env`) and, per
connection, dials the newest endpoint file whose port answers on `host.docker.internal`. Chrome restarting changes the
port and nothing else: no state, no watcher. The node's omp setting `browser.relayUrl: http://127.0.0.1:47824` names it.
No omp code is changed.

**On the Mac, once (Loup); skip to step 3 when step 2's check already shows a live host:**

1. Install the extension and register the native host, with the Mac's omp: `omp browser-relay install`. It loads the
   extension into Chrome and may restart Chrome; with Chrome already running the extension, `omp browser-relay install
   --no-chrome` registers the native host only, then reload the extension at `chrome://extensions`.
2. Check the host runs: `ls -lt ~/.omp/browser-relay/endpoints` shows a file `<pid>-<port>` of a live pid
   (`ps -p <pid>`), and `curl -s http://127.0.0.1:<port>/json/version` prints JSON with `webSocketDebuggerUrl`
   (a 503 `relay extension is not connected` means Chrome is closed or the extension is off).
3. Roll the new service out: `overlord-mac-node up` (it starts `relay-forward` beside `node`).

**On the node, once:** point its omp at the forwarder. The command refuses to overwrite a `config.yml`:

```bash
mc() { docker compose --project-directory ~/.local/share/overlord-mac-node -f ~/.local/share/overlord-mac-node/compose.yml \
  --env-file ~/.local/share/overlord-mac-node/node.env --env-file ~/.local/share/overlord-mac-node/images.env "$@"; }
mc exec -T -u overlord node sh -ec '
  curl -fsS http://127.0.0.1:47824/json/version
  f=/var/lib/overlord/.local/share/overlord/agent/config.yml
  if [ -e "$f" ]; then cat "$f"; echo "$f exists: set browser.relayUrl: http://127.0.0.1:47824 in it by hand (and remove browser.cdpUrl)"; exit 1; fi
  printf "browser:\n  relayUrl: http://127.0.0.1:47824\n" > "$f"; cat "$f"'
```

(`mc` is the compose shell function of step (d), repeated here.) The first line is the proof of the path: the relay's
`/json/version` through the forwarder.

**Proof**, a session on the node: `browser.targets({ app: "relay" })` lists Loup's Chrome tabs; `browser.open({ name:
"gh", app: "relay", url: "https://github.com" })` then reading `meta[name=user-login]` gives `loup-peluso`. A session
that wants the relay passes `app: "relay"`: the `browser.relay` setting stays off, so a closed Chrome never bricks the
browser tool.

Limits:
- No token: the relay has none, loopback is its boundary. It listens on the Mac's `127.0.0.1` (never the LAN), and
  the forwarder on the node's loopback, but anything on the Mac and any container OrbStack runs can reach the Mac's
  loopback port, hence the relay, hence Loup's logged-in Chrome. Same exposure as the node's other loopback forwards.
- The relay exists only while Chrome runs with the extension (and the Mac is awake); otherwise `app: "relay"` fails
  with "No omp browser relay" or an HTTP 503.
- A Mac that also runs an omp terminal session: that omp discovers the same relay; no conflict.
