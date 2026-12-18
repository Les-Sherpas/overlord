#!/usr/bin/env bash
# mac-node-image-check.sh <image>: the volumes a Mac container node mounts (docker/server/mac-node/compose.yml), each
# fresh and empty as on a Mac's first join, are overlord's to write. Docker copies an image mount point's owner and
# mode into an empty named volume at each mount, so a root-owned /var/lib/overlord makes `overlord node join` fail with
# EACCES whatever `overlord-mac-node`'s prepare_volume chowned before. Run by linux-server-image.sh after each build.
set -euo pipefail
img=${1:?mac-node-image-check.sh <image>}
run=$$-$RANDOM
home=mac-node-check-home-$run helper=mac-node-check-helper-$run
trap 'docker volume rm -f "$home" "$helper" >/dev/null' EXIT
docker volume create "$home" >/dev/null
docker volume create "$helper" >/dev/null
# As overlord-mac-node does: a one-off root chown, then overlord in a second container on the same (still empty) volume.
docker run --rm --user 0 -v "$home:/var/lib/overlord" --entrypoint /bin/sh "$img" \
  -c 'chown overlord:overlord /var/lib/overlord && chmod 0750 /var/lib/overlord'
docker run --rm --user overlord -e HOME=/var/lib/overlord -v "$home:/var/lib/overlord" \
  -v "$helper:/run/overlord-mac-helper" --entrypoint /bin/sh "$img" -c '
    mkdir -p /var/lib/overlord/.local/state/overlord \
      || { echo "mac-node-image-check: overlord cannot write the node volume: $(ls -ld /var/lib/overlord)" >&2; exit 1; }
    touch /run/overlord-mac-helper/probe \
      || { echo "mac-node-image-check: overlord cannot write the helper volume: $(ls -ld /run/overlord-mac-helper)" >&2; exit 1; }'
echo "mac-node-image-check: $img: the node's volumes are overlord's"
