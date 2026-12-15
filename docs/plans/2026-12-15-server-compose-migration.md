# Moving an Overlord server from the ansible install to the compose stack

Exact steps for one server (written for overlord-srv, inventory host `loup`, 78.46.139.47), run by the main session on
Loup's go. Design: docs/specs/2026-12-15-server-compose-stack.md. The data directories are reused in place; nothing is
copied. Downtime: from step 5 to step 8, about 10 minutes; **every running session ends at step 5**.

`$S` below is `ssh -i ~/.ssh/overlord-ansible/loup root@78.46.139.47`. `$TAG` is the release whose images are used
(the first release carrying docker/server, e.g. `v10.21.0`).

## Preconditions (each checked, none touches the server)

1. sherpas-infrastructure: the ECR repositories `overlord-server`, `overlord-chrome`, the roles `image-push-overlord`,
   `overlord-signer`, `ecr-pull-overlord`, the KMS key `alias/overlord-release-signing` and the `overlord:publish`
   grants are merged and applied. The KMS key's public half is in overlord-ansible as `roles/stack/files/cosign.pub`.
2. The release `$TAG` exists and its Woodpecker pipeline `linux-server-image` is green: it printed
   `overlord-server:$TAG <registry>/overlord-server@sha256:…` and the same for `overlord-chrome`.
3. overlord-ansible's `stack.yml` is merged (Les-Sherpas/overlord-ansible, feat/server-compose-stack).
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
`/usr/local/sbin/overlord-stack`, and generates `/etc/overlord/sesame.key`. It prints the key's public half
(`ed25519:…`).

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
$S overlord-stack pull $TAG
```

It refuses an image whose signature does not verify against `/etc/overlord/cosign.pub` and changes nothing then.
Then the accounts, dry run:

```bash
$S 'docker run --rm --entrypoint cat $(sed -n "s/^OVERLORD_SERVER_IMAGE=//p" /opt/overlord-stack/images.env) /usr/local/lib/overlord-server/renumber-accounts > /root/renumber-accounts && chmod 0700 /root/renumber-accounts && /root/renumber-accounts'
```

Expected on overlord-srv: `user mimic: 988 -> 2300`, `group mimic: 988 -> 2300`, `user caddy: 987 -> 2400`,
`group caddy: 987 -> 2400` (overlord is already 1000; the session accounts do not exist yet). Anything else: stop here.

## 5. Stop the systemd services (downtime starts; sessions end)

```bash
$S 'systemctl disable --now caddy vigied overlord mimic-hub && systemctl stop overlord-upgrade.path 2>/dev/null; systemctl disable overlord-upgrade.path 2>/dev/null; true'
```

## 6. Renumber

```bash
$S /root/renumber-accounts --apply
```

## 7. Start the stack

```bash
$S overlord-stack up
$S overlord-stack keys
```

`up` runs `setup` first, which prints every owner and mode it changes (the session-isolation layout of overlordd's home,
the code tree's group overlord-agents, the services' directories), then starts mimic, overlordd, Vigie and Caddy, and
waits for overlordd's `/healthz`. `keys` mints nothing on this host unless a key file is missing.

## 8. Check (downtime ends when these pass)

```bash
$S overlord-stack status                                   # every service running, overlord and mimic healthy
curl -fsS https://loup.overlord.sherpas.com/healthz        # Caddy's certificate kept (/var/lib/caddy reused)
$S 'curl -fsS http://127.0.0.1:8790/v1/health'             # Vigie
$S 'ps -eo user:16,cmd | grep -E "^overlord-(s[0-9]+|main) " | head'   # once a session runs: its omp as a pool user
```

In the web app: sign in with the passkey, open a session, run a command in it, check that a node reconnects
(Nodes view) and that the next hourly backup succeeds (Settings → Backup, or the main session's notice).

## 9. Finish the host play

```bash
ansible-playbook stack.yml --limit loup -e stack_tag=$TAG
```

It installs the nightly upgrade timer and leaves the old packages and units installed but disabled, for the rollback.

## Rollback (any time before step 10)

```bash
$S 'overlord-stack compose down && systemctl enable --now mimic-hub overlord vigied caddy'
```

The accounts keep their new numbers (the files were re-owned with them), so the systemd units run on the same data.
The permission changes `setup` made are those session isolation makes; overlordd as `overlord` reads everything as
before. To roll the stack back to its previous images instead: `$S overlord-stack rollback`.

## 10. Retire the ansible install (a week later, once nothing needed a rollback)

```bash
ansible-playbook stack.yml --limit loup --tags retire
```

It purges `overlord`, `mimic-proxyd` and `omp`, removes the units and drop-ins of overlord, mimic-hub, vigied and
caddy, `/opt/vigie`, the tools in `/usr/local/bin` the image now carries, and the apt sources only they used.
