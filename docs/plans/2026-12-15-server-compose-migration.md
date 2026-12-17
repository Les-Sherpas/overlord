# Moving an Overlord server from the ansible install to the compose stack

Exact steps for one server (written for overlord-srv, inventory host `loup`, 78.46.139.47), run by the main session on
Loup's go. Design: docs/specs/2026-12-15-server-compose-stack.md. The data directories are reused in place; nothing is
copied. Downtime: from step 5 to step 8, about 10 minutes plus step 6's image download; **every running session ends at
step 5**.

`$S` below is `ssh -i ~/.ssh/overlord-ansible/loup root@78.46.139.47`. `TAG=v10.22.0`: the release whose images are
used, the first whose images release.yml's `servers` job built.

## Preconditions (each checked, none touches the server)

1. sherpas-infrastructure: the ECR repositories `overlord-server`, `overlord-chrome`, the roles `image-push-overlord`,
   `overlord-signer`, `ecr-pull-overlord`, the KMS key `alias/overlord-release-signing` and the `overlord:publish`
   grants are merged and applied. The KMS key's public half is in overlord-ansible as `roles/stack/files/cosign.pub`.
2. The release `$TAG` exists and the `release / server-index` job of its release.yml run is green (it assembled, tagged
   and signed `overlord-server`, `overlord-chrome` and `overlord-ecluse`):
   `GH_TOKEN=$(gh auth token -u loup-peluso) gh run list --repo Les-Sherpas/overlord --workflow release.yml --limit 3`,
   then `gh run view <id> --repo Les-Sherpas/overlord --json jobs --jq '.jobs[]|select(.name|test("server"))|[.name,.conclusion]'`
   prints `success`.
3. overlord-ansible's `stack.yml` is merged, and so is `overlord_stack: true` in `host_vars/loup/vars.yml` (stack.yml
   refuses a host without it, site.yml refuses one with it); the laptop's overlord-ansible checkout has pulled main.
4. Nothing else runs in Docker on the server that needs Docker's bridge NAT (the stack turns Docker's iptables off):
   `$S docker ps --format '{{.Names}} {{.Networks}}'` prints nothing, or only containers on `host`. Otherwise set
   `docker_iptables: true` for the host before step 2.

## 1. Record what runs now (reversible: read-only)

```bash
$S 'dpkg-query -W overlord mimic-proxyd omp; /usr/local/bin/vigie --version; systemctl is-active overlord mimic-hub vigied caddy tailscaled; id overlord; id mimic; id caddy' | tee ~/overlord-srv-before.txt
$S 'tar -C / --zstd -cf /root/pre-stack-$(date +%F).tar.zst etc/overlord etc/caddy etc/systemd/system/overlord.service.d var/lib/mimic/state var/lib/caddy var/lib/overlord/.local/state/overlord/state.db var/lib/overlord/.config/overlord var/lib/overlord/.local/state/vigie var/lib/overlord/.config/vigie'
```

The tarball holds every file the switch rewrites (owners, settings); the workspaces and the code tree keep their
contents and only change group and mode bits (step 7).

## 2. Prepare the host (no service stops)

```bash
cd overlord-ansible
ansible-playbook stack.yml --limit loup --tags prepare -e stack_tag=$TAG
```

It installs Docker's daemon.json (`iptables: false`; restarts dockerd, which runs no Overlord container yet), cosign and
sesame at their pins, `/etc/overlord/cosign.pub`, `/opt/overlord-stack/host.env`, the new `/etc/overlord/overlord.env`,
and generates `/etc/overlord/sesame.key`. It prints the key's public half (`ed25519:…`). It does not install
`/usr/local/sbin/overlord-stack`: the first one comes out of the verified image, in step 4.

## 3. Register the server with the credential broker

Open a sherpas-infrastructure pull request adding the workload (one per server):

```yaml
  - name: overlord-server-loup
    kind: workload
    federation:
      - key: { public_key: "ed25519:<printed in step 2>" }
    allow:
      - aws: { role: ecr-pull-overlord }
```

Merge and apply it (the broker reloads its registry), then check from the server:

```bash
$S 'SESAME_URL=https://sesame.sherpas.com SESAME_AUTH=key:overlord-server-loup:/etc/overlord/sesame.key sesame whoami'
```

## 4. Pull and verify the images (no service stops)

```bash
ansible-playbook stack.yml --limit loup --tags pull -e stack_tag=$TAG
```

"The first overlord-stack, out of the verified server image" installs `/usr/local/sbin/overlord-stack`, then "The
release's images, verified and pinned" runs `overlord-stack pull $TAG`. A signature that does not verify against
`/etc/overlord/cosign.pub` fails the run and changes nothing.
Then the accounts, dry run:

```bash
$S 'docker run --rm --entrypoint cat $(sed -n "s/^OVERLORD_SERVER_IMAGE=//p" /opt/overlord-stack/images.env) /usr/local/lib/overlord-server/renumber-accounts > /root/renumber-accounts && chmod 0700 /root/renumber-accounts && /root/renumber-accounts'
```

Expected on overlord-srv: `user  mimic: 988 -> 2300`, `user  caddy: 987 -> 2400`, `group mimic: 988 -> 2300`,
`group caddy: 987 -> 2400`, then `renumber-accounts: dry run; --apply to do it` (overlord is already 1000; the session
accounts do not exist yet). Four `<unit> is running: stop it first` lines on stderr are normal in a dry run. Any
`overlord-*` line or `belongs to`: stop here.

v10.22.0's renumber-accounts walks Docker's and containerd's storage too, so a file of a pulled image layer whose
number is mimic's or caddy's old one would be re-owned, corrupting the image. So no image of the stack stays on disk
through step 6: remove them now (the copy of renumber-accounts in /root and images.env stay), then check that no other
image file carries those numbers.

```bash
$S 'docker image ls --no-trunc --filter reference="*/overlord-server" --filter reference="*/overlord-chrome"'   # for the record
$S 'docker image rm -f $(docker image ls --no-trunc -q --filter reference="*/overlord-server" --filter reference="*/overlord-chrome" | sort -u)'
$S 'o="-uid $(id -u mimic) -o -uid $(id -u caddy) -o -gid $(getent group mimic | cut -d: -f3) -o -gid $(getent group caddy | cut -d: -f3)"; find /var/lib/docker /var/lib/containerd -xdev \( $o \) 2>/dev/null | head'
```

The last command prints nothing. A path it prints belongs to another image or container: remove that too, or stop here.

## 5. Stop the systemd services (downtime starts; sessions end)

```bash
$S 'systemctl disable --now caddy vigied overlord mimic-hub && systemctl stop overlord-upgrade.path 2>/dev/null; systemctl disable overlord-upgrade.path 2>/dev/null; true'
```

## 6. Renumber, then pull the images again

```bash
$S /root/renumber-accounts --apply
$S 'id mimic; id caddy'                                     # 2300/2300 and 2400/2400
$S overlord-stack pull $TAG
```

`--apply` prints `group mimic is 2300`, `group caddy is 2400`, `user mimic is 2300`, `user caddy is 2400`. The pull logs
in through the broker, downloads the images step 4 removed, verifies their signatures again and prints `already on
<the digest step 4 pinned>`; it is the step's longest part. A release whose renumber-accounts skips `/var/lib/docker` and
`/var/lib/containerd` needs neither step 4's removal nor this pull.

## 7. Start the stack

```bash
$S overlord-stack up
$S overlord-stack keys
```

`up` runs `setup` first, which prints every owner and mode it changes (the session-isolation layout of overlordd's home,
the code tree's group overlord-agents, the services' directories), then starts mimic, overlordd, Vigie and Caddy,
waits for overlordd's `/healthz`, and ends with what the hub serves: `the hub serves <n> models`, or `the hub has no
Claude account connected`. `keys` mints nothing on this host unless a key file is missing.

A fresh stack's hub has no Claude account until one signs in. Either:

- `$S overlord-stack mimic-login` (with a terminal: `ssh -t`): it prints the sign-in link, reads the `<code>#<state>` the
  page ends on, gives it to the hub and waits for `/v1/models` to answer 200; overlordd writes its `models.yml` within a
  minute. Without a terminal, it prints the link and stops; `$S "overlord-stack mimic-login '<code>#<state>'"` finishes
  that sign-in (a new start replaces it).
- or the web app: Settings › Models (and the setup page) show "Connect your Claude account" while the hub has none.

## 8. Check (downtime ends when these pass)

```bash
$S overlord-stack status                                   # every service running, overlord and mimic healthy
curl -fsS https://loup.overlord.sherpas.com/healthz        # Caddy's certificate kept (/var/lib/caddy reused)
$S 'curl -fsS http://127.0.0.1:8790/v1/health'             # Vigie
$S 'ps -eo user:16,cmd | grep -E "^overlord-(s[0-9]+|main) " | head'   # once a session runs: its omp as a pool user
```

In the web app: sign in with the passkey, open a session, run a command in it, check that a node reconnects
(Nodes view) and that the next hourly backup succeeds (Settings → Backup, or the main session's notice).

## 9. Finish the host play (laptop)

```bash
ansible-playbook stack.yml --limit loup -e stack_tag=$TAG
```

It installs the nightly upgrade timer and leaves the old packages and units installed but disabled, for the rollback.

## Rollback (any time before step 10)

```bash
$S 'systemctl disable --now overlord-stack-upgrade.timer 2>/dev/null; overlord-stack compose down && systemctl enable --now mimic-hub overlord vigied caddy overlord-upgrade.path'
```

The timer goes first: after step 9 its nightly `overlord-stack upgrade latest` would start the stack again beside the
systemd units. Then revert `overlord_stack: true` in overlord-ansible's `host_vars/loup/vars.yml` before any site.yml
run (site.yml refuses the host while it is true).

The accounts keep their new numbers (the files were re-owned with them), so the systemd units run on the same data.
The permission changes `setup` made are those session isolation makes; overlordd as `overlord` reads everything as
before. To roll the stack back to its previous images instead: `$S overlord-stack rollback`.

## 10. Retire the ansible install (a week later, once nothing needed a rollback)

```bash
ansible-playbook stack.yml --limit loup --tags retire
```

It purges `overlord`, `mimic-proxyd` and `omp`, removes the units and drop-ins of overlord, mimic-hub, vigied and
caddy, `/opt/vigie`, the tools in `/usr/local/bin` the image now carries, and the apt sources only they used.
