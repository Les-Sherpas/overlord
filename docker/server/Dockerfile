# syntax=docker/dockerfile:1.7
# The images of an Overlord server's compose stack (docs/specs/2026-12-15-server-compose-stack.md), amd64 only:
#   server  overlordd and everything its sessions run with, Mimic's hub (proxyd), Vigie, Caddy, the stack's scripts
#   chrome  the server image plus Chrome, Xvfb and fonts, for `overlord __browser-host`
# Build context: this directory. Two inputs are not in git:
#   dist/    the /opt/overlord tree of the release (bin/overlord, web/dist, version.json): the `overlord` deb's, unpacked
#            by .woodpecker/scripts/linux-server-image.sh; docker/server/ci-isolation.sh lays out a CI build instead
#   vendor/  the private releases pinned below (proxyd, Vigie, omp), fetched by docker/server/fetch-vendor; each one
#            absent is left out of the image, and REQUIRE_VENDOR=1 (the release build) refuses that

# Everything installed from outside Debian's archive, each at one version and its sha256 (amd64: every Overlord server
# is x86_64). A bump changes the version and its sha256 together; the build refuses a download whose sha256 differs.

# Public downloads.
ARG GH_VERSION=2.106.0
ARG GH_SHA256=a476449fa9625413c54a3734eded62e9e480e49f421ff08e7f3b3879c059a033
ARG JUST_VERSION=1.59.0
ARG JUST_SHA256=409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e
ARG BUN_VERSION=1.4.4
ARG BUN_SHA256=bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c
ARG NODE_VERSION=26.13.1
ARG NODE_SHA256=5c063e46bab0fbc1c17cc445d7ff129cbdcd0471be6ed83b6ab864f8143bc864
ARG SOPS_VERSION=3.13.3
ARG SOPS_SHA256=e5bec3346a873ae91d871550f3e698c1aad962aff462a080e40f25fde17fef6b
ARG YQ_VERSION=4.54.3
ARG YQ_SHA256=129534601871538efe0ba4c5e62a34fb1d5f469bcb975c4fddeb467d82974973
ARG UV_VERSION=0.13.10
ARG UV_SHA256=bf65ac1a0af10f92c522d91ac096c7c0a39657647b155577e7836c2cbbb4526c
ARG ONNXRUNTIME_VERSION=1.32.0
ARG ONNXRUNTIME_SHA256=bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503
ARG RTK_VERSION=1.3.0
ARG RTK_PROXY_SHA256=bbd7f923ae5f9b499c415a3e8c243eba6b628d9e57b2874298ff095510e16049
# 1Password's .deb (pool/main/1/1password-cli/1password-cli-<version>.amd64.deb of its apt repository).
ARG OP_VERSION=2.43.0-1
ARG OP_SHA256=97ae1eb3cae259f3c4b8306c9e1a5916ab2f06b0da106185531c4bdda2dceb89
# @bitwarden/cli from npm: npm checks the registry's integrity hash of this exact version.
ARG BW_VERSION=2026.11.2
ARG OHMYZSH_COMMIT=8e3f188f0163b652e8c899bc47aae5ba66cfce45
# Chrome (the chrome image): Google's apt pool keeps only recent builds, so a bump is needed once this one is dropped.
ARG CHROME_VERSION=159.0.8154.58-1
ARG CHROME_SHA256=5ab9d93f3a84a2b1d9b5f40ef0561a5f67a242c073988054654f97ba2fa98e9a
# Caddy, built with xcaddy: the Go checksum database verifies every module at these versions.
ARG XCADDY_VERSION=0.4.7
ARG CADDY_VERSION=2.11.9
ARG CADDY_ROUTE53_VERSION=1.6.0
ARG LIBDNS_ROUTE53_VERSION=1.6.0

# Private releases, fetched with gh by docker/server/fetch-vendor into vendor/ before the build.
# Mimic's hub: proxyd-linux-amd64 of Les-Sherpas/mimic's proxyd-v<version> release.
ARG PROXYD_VERSION=1.15.0
ARG PROXYD_SHA256=7906ed1ba6606270d1d12d0959589d3dfe1bc0f7578e82da75006559422b5719
# Vigie: vigie-x86_64-unknown-linux-gnu.tar.gz of Les-Sherpas/vigie's v<version> release.
ARG VIGIE_VERSION=0.3.0
ARG VIGIE_SHA256=83f7da70f78ce4910d20f3e5c177d375f7be820ed8b1999b1b34bf67048bbfd2
# omp, the Les Sherpas fork: omp_<version>_amd64.deb of Les-Sherpas/homebrew-tap's omp-v<version> release.
ARG OMP_VERSION=19.6.0-spare.1
ARG OMP_SHA256=c99216cb0693300b149a75bd4a5a855c086fc5f259737a7d2c7f4a301b57b646

ARG DEBIAN_IMAGE=debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
ARG GOLANG_IMAGE=golang:1.27.5-trixie@sha256:0927a69e8e51ee2a7c8a9eebd81faf0dc9b363f3192a7e84f8c9b41635565f3c

# ---------------------------------------------------------------- Caddy with the Route53 DNS-01 plugin
FROM ${GOLANG_IMAGE} AS caddy
ARG XCADDY_VERSION
ARG CADDY_VERSION
ARG CADDY_ROUTE53_VERSION
ARG LIBDNS_ROUTE53_VERSION
ENV GOFLAGS=-mod=mod CGO_ENABLED=0
RUN go install "github.com/caddyserver/xcaddy/cmd/xcaddy@v${XCADDY_VERSION}" \
 && xcaddy build "v${CADDY_VERSION}" --output /caddy \
      --with "github.com/caddy-dns/route53@v${CADDY_ROUTE53_VERSION}" \
      --with "github.com/libdns/route53@v${LIBDNS_ROUTE53_VERSION}" \
 && /caddy build-info | grep -E "^dep\s+github.com/caddy-dns/route53\s+v${CADDY_ROUTE53_VERSION}\s" \
 && /caddy version | grep -q "^v${CADDY_VERSION}"

# ---------------------------------------------------------------- downloads, each checked against its sha256
FROM ${DEBIAN_IMAGE} AS tools
ARG GH_VERSION
ARG GH_SHA256
ARG JUST_VERSION
ARG JUST_SHA256
ARG BUN_VERSION
ARG BUN_SHA256
ARG NODE_VERSION
ARG NODE_SHA256
ARG SOPS_VERSION
ARG SOPS_SHA256
ARG YQ_VERSION
ARG YQ_SHA256
ARG UV_VERSION
ARG UV_SHA256
ARG ONNXRUNTIME_VERSION
ARG ONNXRUNTIME_SHA256
ARG RTK_VERSION
ARG RTK_PROXY_SHA256
ARG OP_VERSION
ARG OP_SHA256
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl unzip xz-utils \
 && rm -rf /var/lib/apt/lists/*
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
RUN dl() { curl -fsSL --retry 3 -o "$1" "$2"; echo "$3  $1" | sha256sum -c - >/dev/null; }; \
    mkdir -p /out/usr/local/bin /out/usr/local/node /out/opt/overlord/lib /out/deb /t; cd /t; \
    dl gh.tgz "https://github.com/cli/cli/releases/download/v${GH_VERSION}/gh_${GH_VERSION}_linux_amd64.tar.gz" "$GH_SHA256"; \
    tar -xzf gh.tgz --strip-components=2 -C /out/usr/local/bin "gh_${GH_VERSION}_linux_amd64/bin/gh"; \
    dl just.tgz "https://github.com/casey/just/releases/download/${JUST_VERSION}/just-${JUST_VERSION}-x86_64-unknown-linux-musl.tar.gz" "$JUST_SHA256"; \
    tar -xzf just.tgz -C /out/usr/local/bin just; \
    dl bun.zip "https://github.com/oven-sh/bun/releases/download/bun-v${BUN_VERSION}/bun-linux-x64.zip" "$BUN_SHA256"; \
    unzip -q bun.zip; install -m 0755 bun-linux-x64/bun /out/usr/local/bin/bun; ln -s bun /out/usr/local/bin/bunx; \
    dl node.txz "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" "$NODE_SHA256"; \
    tar -xJf node.txz --strip-components=1 -C /out/usr/local/node; \
    dl /out/usr/local/bin/sops "https://github.com/getsops/sops/releases/download/v${SOPS_VERSION}/sops-v${SOPS_VERSION}.linux.amd64" "$SOPS_SHA256"; \
    dl /out/usr/local/bin/yq "https://github.com/mikefarah/yq/releases/download/v${YQ_VERSION}/yq_linux_amd64" "$YQ_SHA256"; \
    dl uv.tgz "https://github.com/astral-sh/uv/releases/download/${UV_VERSION}/uv-x86_64-unknown-linux-gnu.tar.gz" "$UV_SHA256"; \
    tar -xzf uv.tgz --strip-components=1 -C /out/usr/local/bin uv-x86_64-unknown-linux-gnu/uv uv-x86_64-unknown-linux-gnu/uvx; \
    dl ort.tgz "https://github.com/microsoft/onnxruntime/releases/download/v${ONNXRUNTIME_VERSION}/onnxruntime-linux-x64-${ONNXRUNTIME_VERSION}.tgz" "$ONNXRUNTIME_SHA256"; \
    tar -xzf ort.tgz -O "onnxruntime-linux-x64-${ONNXRUNTIME_VERSION}/lib/libonnxruntime.so.${ONNXRUNTIME_VERSION}" > /out/opt/overlord/lib/libonnxruntime.so; \
    dl rtk.tgz "https://github.com/rtk-ai/rtk/releases/download/v${RTK_VERSION}/rtk-proxy-x86_64-unknown-linux-musl.tar.gz" "$RTK_PROXY_SHA256"; \
    tar -xzf rtk.tgz -C /out/usr/local/bin rtk-proxy; \
    dl /out/deb/1password-cli.deb "https://downloads.1password.com/linux/debian/amd64/pool/main/1/1password-cli/1password-cli-${OP_VERSION}.amd64.deb" "$OP_SHA256"; \
    chmod 0755 /out/usr/local/bin/*; rm -rf /t

# ---------------------------------------------------------------- server
FROM ${DEBIAN_IMAGE} AS server
ARG OHMYZSH_COMMIT
ARG BW_VERSION
ARG PROXYD_SHA256
ARG VIGIE_SHA256
ARG OMP_VERSION
ARG OMP_SHA256
ARG REQUIRE_VENDOR=0
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
# The runtime set roles/base installed on the host: what overlordd, its backups and the agents' builds run.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl wget git openssh-client rsync perl unzip zip xz-utils bzip2 file less jq ripgrep fd-find \
      age python3 procps psmisc iproute2 iputils-ping bind9-dnsutils util-linux sqlite3 tzdata tini \
      build-essential cmake pkg-config libatomic1 libssl-dev \
      zsh fzf zsh-autosuggestions zsh-syntax-highlighting htop tmux \
 && ln -s /usr/bin/fdfind /usr/local/bin/fd \
 && rm -rf /var/lib/apt/lists/*
# The accounts (spec §3): fixed ids, so the host's files and these agree; docker/server/check-pins checks them
# (its plan lists them too: change both) against each other and the base image before any build. 32 pool users; OVERLORD_SESSION_POOL_SIZE
# picks how many overlordd leases.
RUN account() { groupadd -g "$2" "$1"; useradd -r -u "$2" -g "$1" -G overlord-agents -d "$3" -M -s /usr/sbin/nologin "$1"; }; \
    groupadd -g 1000 overlord && groupadd -g 2000 overlord-agents && groupadd -g 2201 overlord-cdp \
 && useradd -u 1000 -g overlord -d /var/lib/overlord -M -s /usr/bin/zsh overlord \
 && account overlord-code 2001 /var/lib/overlord-code \
 && account overlord-main 2002 /var/lib/overlord-slots/overlord-main \
 && for n in $(seq -w 1 32); do account "overlord-s$n" "21$n" "/var/lib/overlord-slots/overlord-s$n"; done \
 && useradd -r -u 2200 -g overlord-cdp -d /var/lib/overlord-chrome -M -s /usr/sbin/nologin overlord-chrome \
 && groupadd -g 2300 mimic && useradd -r -u 2300 -g mimic -d /var/lib/mimic -M -s /usr/sbin/nologin mimic \
 && groupadd -g 2400 caddy && useradd -r -u 2400 -g caddy -d /var/lib/caddy -M -s /usr/sbin/nologin caddy \
 && usermod -aG "overlord-agents,overlord-cdp,overlord-main,$(seq -f 'overlord-s%02g' -s, 1 32)" overlord \
 && passwd -l overlord >/dev/null

COPY --from=tools /out/ /
COPY --from=caddy /caddy /usr/local/bin/caddy
# 1password-cli's postinst makes group onepassword-cli (op is setgid to it) with a bare `groupadd`, at the first free gid
# from 1000: made here first at a fixed one (2500), so its gid never depends on what else the image holds.
RUN groupadd -g 2500 onepassword-cli \
 && apt-get update && apt-get install -y --no-install-recommends /deb/1password-cli.deb && rm -rf /deb /var/lib/apt/lists/* \
 && echo /opt/overlord/lib > /etc/ld.so.conf.d/overlord.conf && ldconfig \
 && PATH=/usr/local/node/bin:$PATH npm install --global --no-fund --no-audit --no-update-notifier --loglevel=error \
      "@bitwarden/cli@${BW_VERSION}" \
 && git clone --quiet --filter=blob:none https://github.com/ohmyzsh/ohmyzsh.git /usr/local/share/oh-my-zsh \
 && git -C /usr/local/share/oh-my-zsh checkout --quiet "$OHMYZSH_COMMIT" \
 && rm -rf /usr/local/share/oh-my-zsh/.git /root/.npm

# The private releases, those present (vendor/: docker/server/fetch-vendor).
COPY vendor/ /tmp/vendor/
RUN cd /tmp/vendor; missing=; \
    if [ -f proxyd-linux-amd64 ]; then \
      echo "$PROXYD_SHA256  proxyd-linux-amd64" | sha256sum -c - >/dev/null; install -m 0755 proxyd-linux-amd64 /usr/bin/proxyd; \
    else missing="$missing proxyd"; fi; \
    if [ -f vigie-x86_64-unknown-linux-gnu.tar.gz ]; then \
      echo "$VIGIE_SHA256  vigie-x86_64-unknown-linux-gnu.tar.gz" | sha256sum -c - >/dev/null; \
      tar -xzf vigie-x86_64-unknown-linux-gnu.tar.gz -C /usr/local/bin vigie vigied; \
    else missing="$missing vigie"; fi; \
    if [ -f "omp_${OMP_VERSION}_amd64.deb" ]; then \
      echo "$OMP_SHA256  omp_${OMP_VERSION}_amd64.deb" | sha256sum -c - >/dev/null; \
      apt-get update; apt-get install -y --no-install-recommends "./omp_${OMP_VERSION}_amd64.deb"; rm -rf /var/lib/apt/lists/*; \
    else missing="$missing omp"; fi; \
    rm -rf /tmp/vendor; \
    if [ -n "$missing" ]; then \
      [ "$REQUIRE_VENDOR" = 1 ] && { echo "vendor/ lacks:$missing (docker/server/fetch-vendor)" >&2; exit 1; }; \
      echo "left out:$missing" > /etc/overlord-server-incomplete; \
    fi

# The release's /opt/overlord (dist/), and the stack's own files.
COPY dist/ /opt/overlord/
COPY share-tree.sh setup entrypoint overlord-stack renumber-accounts daemon-settings.py vigie-pair.py vigie-seed.py \
     /usr/local/lib/overlord-server/
COPY compose.yml Caddyfile shell/zshrc /usr/local/share/overlord-server/
RUN chmod 0755 /usr/local/lib/overlord-server/* \
 && test -x /opt/overlord/bin/overlord \
 && ln -s /opt/overlord/bin/overlord /usr/local/bin/overlord \
 && install -d -m 0755 /var/lib/overlord /var/lib/overlord-sessions /var/lib/overlord-slots /var/lib/overlord-code \
      /var/lib/mimic /var/lib/caddy /var/lib/overlord-chrome /run/overlord-chrome /etc/overlord

ENV PATH=/usr/local/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    OVERLORD_INSTALL_DIR=/opt/overlord \
    LANG=C.UTF-8
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/lib/overlord-server/entrypoint"]
CMD ["overlord"]

# ---------------------------------------------------------------- chrome
FROM server AS chrome
ARG CHROME_VERSION
ARG CHROME_SHA256
RUN curl -fsSL --retry 3 -o /tmp/chrome.deb \
      "https://dl.google.com/linux/chrome/deb/pool/main/g/google-chrome-stable/google-chrome-stable_${CHROME_VERSION}_amd64.deb" \
 && echo "${CHROME_SHA256}  /tmp/chrome.deb" | sha256sum -c - >/dev/null \
 && apt-get update \
 && apt-get install -y --no-install-recommends /tmp/chrome.deb xvfb fonts-liberation fonts-noto-color-emoji \
 && rm -rf /tmp/chrome.deb /var/lib/apt/lists/* /etc/apt/sources.list.d/google-chrome.list /etc/cron.daily/google-chrome
# Chrome's managed policy (server-chrome-live-view's contract): no file:// or view-source:, no download, no DevTools
# for the profile's pages, no sign-in or sync. Defence in depth behind overlordd's gateway.
COPY chrome/overlord-policy.json /etc/opt/chrome/policies/managed/overlord.json
RUN chmod 0644 /etc/opt/chrome/policies/managed/overlord.json
CMD ["chrome"]
