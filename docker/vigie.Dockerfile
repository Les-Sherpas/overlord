# syntax=docker/dockerfile:1.7
# Vigie (the to-do service: `vigied` and `vigie`) beside Overlord. The release binaries need glibc 2.39, newer than the
# Overlord image's Debian, so this image is Ubuntu 24.04. Fetch the release first: docker/vigie-fetch.
# sops comes from the Overlord image: Vigie's mcp.json headers may be `!sops -d …` commands.
ARG OVERLORD_IMAGE=overlord:local
FROM ${OVERLORD_IMAGE} AS overlord

FROM ubuntu:24.04
ARG OVERLORD_UID=1000
ARG OVERLORD_GID=1000
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl age tini tzdata \
 && rm -rf /var/lib/apt/lists/* \
 && (userdel -r ubuntu 2>/dev/null || true) \
 && groupadd -o -g "$OVERLORD_GID" vigie \
 && useradd -m -u "$OVERLORD_UID" -g vigie -s /bin/bash vigie
COPY --from=overlord /usr/local/bin/sops /usr/local/bin/sops
COPY docker/vigie/vigie-aarch64-unknown-linux-gnu.tar.gz docker/vigie/SHA256SUMS /tmp/vigie/
RUN cd /tmp/vigie \
 && grep " vigie-aarch64-unknown-linux-gnu.tar.gz\$" SHA256SUMS | sha256sum -c \
 && tar -C /usr/local/bin -xzf vigie-aarch64-unknown-linux-gnu.tar.gz \
 && rm -rf /tmp/vigie

ENV HOME=/home/vigie
USER vigie
WORKDIR /home/vigie
VOLUME ["/home/vigie"]
EXPOSE 8790
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["vigied"]
