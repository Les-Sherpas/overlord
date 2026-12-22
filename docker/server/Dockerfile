# syntax=docker/dockerfile:1.7
# The images of an Overlord server's compose stack (docs/specs/2026-12-15-server-compose-stack.md):
#   server  overlordd and everything its sessions run with, Mimic's hub (proxyd), Vigie, Caddy, the stack's scripts;
#           linux/amd64 (the servers) and linux/arm64 (Mac nodes, docs/specs/2026-12-15-mac-node-compose.md), each
#           built natively on its own architecture (BuildKit's TARGETARCH picks the pins)
#   chrome  the server image plus Chrome, Xvfb and fonts, for `overlord __browser-host`; linux/amd64 only
# server-base is the server image without dist/ and the stack's own files: the release builds it while the deb is still
# compiling (scripts/ci/linux-server-image.sh prebuild), so the server build that follows only adds dist/ on top.
# Build context: this directory. Two inputs are not in git:
#   dist/    the /opt/overlord tree of the release (bin/overlord, web/dist, version.json): the `overlord` deb's, unpacked
#            by scripts/ci/linux-server-image.sh
#   vendor/  the releases pinned below (proxyd, Vigie, omp), fetched by docker/server/fetch-vendor for one
#            architecture; each one absent for the built architecture is left out of the image, and REQUIRE_VENDOR=1
#            (the release build) refuses that

# Everything installed from outside Debian's archive, each at one version and, per architecture, its sha256
# (<NAME>_SHA256_<TARGETARCH>). A bump changes the version and both sha256 together; the build refuses a download whose
# sha256 differs. A URL spells the architecture with ${TARGETARCH} (amd64, arm64) or with one of the spellings below
# (<NAME>_<TARGETARCH>), which the build and docker/server/check-pins resolve alike.
ARG GNU_ARCH_amd64=x86_64
ARG GNU_ARCH_arm64=aarch64
ARG NODE_ARCH_amd64=x64
ARG NODE_ARCH_arm64=arm64
ARG BUN_ARCH_amd64=x64
ARG BUN_ARCH_arm64=aarch64
ARG SSM_ARCH_amd64=64bit
ARG SSM_ARCH_arm64=arm64

# Public downloads.
ARG GH_VERSION=2.106.0
ARG GH_SHA256_amd64=a476449fa9625413c54a3734eded62e9e480e49f421ff08e7f3b3879c059a033
ARG GH_SHA256_arm64=5e8a0c51e1a8345f36bd0b8bb88604b6a5388df16f3ab3e3b9b6d794fa223a67
ARG JUST_VERSION=1.59.0
ARG JUST_SHA256_amd64=409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e
ARG JUST_SHA256_arm64=23871b1702bfd550fb5f901778fd4290ecf2ee034a45a889fbe96d89b188086d
ARG BUN_VERSION=1.4.4
ARG BUN_SHA256_amd64=bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c
ARG BUN_SHA256_arm64=baa6bb36f51d6e58561e02bbea825038a9df454f673d6d776e8bbf86f8c7850e
ARG NODE_VERSION=26.13.1
ARG NODE_SHA256_amd64=5c063e46bab0fbc1c17cc445d7ff129cbdcd0471be6ed83b6ab864f8143bc864
ARG NODE_SHA256_arm64=89e1853138db51e8b82d3e98ba9c0d3f2956a28e5e55ea1b7e12d25aae92d5dd
ARG SOPS_VERSION=3.13.3
ARG SOPS_SHA256_amd64=e5bec3346a873ae91d871550f3e698c1aad962aff462a080e40f25fde17fef6b
ARG SOPS_SHA256_arm64=53b0abacd38ef1b12a66d6c100956691b9cefce018d91f81e73ddf7438b94d77
ARG YQ_VERSION=4.54.3
ARG YQ_SHA256_amd64=129534601871538efe0ba4c5e62a34fb1d5f469bcb975c4fddeb467d82974973
ARG YQ_SHA256_arm64=89f69310b61b68d1245065a1241d1fc843f7a36cd6103ffd77ad987613bd1b67
ARG UV_VERSION=0.13.10
ARG UV_SHA256_amd64=bf65ac1a0af10f92c522d91ac096c7c0a39657647b155577e7836c2cbbb4526c
ARG UV_SHA256_arm64=14590f644805a6234ffe071154340669e38137f38e60aa9629690119704107d2
ARG ONNXRUNTIME_VERSION=1.32.0
ARG ONNXRUNTIME_SHA256_amd64=bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503
ARG ONNXRUNTIME_SHA256_arm64=81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939
ARG RTK_VERSION=1.3.0
ARG RTK_PROXY_SHA256_amd64=bbd7f923ae5f9b499c415a3e8c243eba6b628d9e57b2874298ff095510e16049
ARG RTK_PROXY_SHA256_arm64=a35f59d9a3cfb20740f3c3845aa81001addce5cffe96d8c267e5ea9fdc67e05f
# AWS CLI v2 (its installer's tree under /usr/local/aws-cli) and the Session Manager plugin (the binary alone, out of
# AWS's ubuntu deb), for bin/aws-admin-run and bin/k3s-shell.
ARG AWSCLI_VERSION=2.44.2
ARG AWSCLI_SHA256_amd64=42d4fca8d3bbab5de734bab00318ddda03d61a7f7dac6dfda7b683b704c1001d
ARG AWSCLI_SHA256_arm64=cdd0573ef9b806a0509739f8bf4a500c6b754bfcebe72e3fe96c504e4634d56e
ARG SSM_PLUGIN_VERSION=1.2.936.0
ARG SSM_PLUGIN_SHA256_amd64=f042771a760edf8397c05bcd163179b60016ef2c374cab8df3d9da91e5da6200
ARG SSM_PLUGIN_SHA256_arm64=487b4480f4f15855f2fe92c83688e727adabd8eba13b89b7e919318cb3c6ca35
# 1Password's .deb (pool/main/1/1password-cli/1password-cli-<version>.<arch>.deb of its apt repository).
ARG OP_VERSION=2.43.0-1
ARG OP_SHA256_amd64=97ae1eb3cae259f3c4b8306c9e1a5916ab2f06b0da106185531c4bdda2dceb89
ARG OP_SHA256_arm64=6d0d28452572e780ee9c552ba11f4c0892d04f660987b9fcd56a054b0b5194d8
# The team's credential broker client (Les-Sherpas/sesame release assets; SHA256SUMS of the release): a session gets a
# static secret its gate needs (`sesame get npm-read`) as its machine's workload, SESAME_URL and SESAME_AUTH set by the
# stack (overlord-ansible) or by overlord-mac-node.
ARG SESAME_VERSION=0.1.13
ARG SESAME_SHA256_amd64=a068af0d34fdd41617628d51edec20174231cea62e3ee086bd5f88646eec785e
ARG SESAME_SHA256_arm64=56dbdeb6a7f893a2e03cf9baf85bb9fdfc8dd98bf5418917d6db0a24c00cd038
# @bitwarden/cli from npm: npm checks the registry's integrity hash of this exact version.
ARG BW_VERSION=2026.11.2
ARG OHMYZSH_COMMIT=8e3f188f0163b652e8c899bc47aae5ba66cfce45
# Chrome (the chrome image, amd64 only): Google's apt pool keeps only recent builds, so a bump is needed once this one
# is dropped.
ARG CHROME_VERSION=159.0.8154.58-1
ARG CHROME_SHA256=5ab9d93f3a84a2b1d9b5f40ef0561a5f67a242c073988054654f97ba2fa98e9a
# Caddy, built with xcaddy: the Go checksum database verifies every module at these versions.
ARG XCADDY_VERSION=0.4.7
ARG CADDY_VERSION=2.11.9
ARG CADDY_ROUTE53_VERSION=1.6.0
ARG LIBDNS_ROUTE53_VERSION=1.6.0

# Releases, fetched with gh by docker/server/fetch-vendor into vendor/ before the build (proxyd and omp are private).
# Mimic's hub: proxyd-linux-<TARGETARCH> of Les-Sherpas/mimic's proxyd-v<version> release.
ARG PROXYD_VERSION=1.18.0
ARG PROXYD_SHA256_amd64=5a4b6f227e4d11c134aba3ff01d244df4b35957e7d00c8070d8b6b5ab1bef4ef
ARG PROXYD_SHA256_arm64=ae06e82733c657d60ab25a9e61e5546019122ae2785ce06b8132c5462f047c44
# Vigie: vigie-<GNU_ARCH>-unknown-linux-gnu.tar.gz of the public Les-Sherpas/vigie's v<version> release.
ARG VIGIE_VERSION=0.3.1
ARG VIGIE_SHA256_amd64=931176fc57207985b1dbada0ad7e1855a2624178209d1753e17109650f9f93a2
ARG VIGIE_SHA256_arm64=a8b773f9d08b9a0fb7e71764fa91fa20be2eb73581baf68848ab3cd194b03542
# omp, the Les Sherpas fork: omp_<version>_<TARGETARCH>.deb of Les-Sherpas/homebrew-tap's omp-v<version> release.
ARG OMP_VERSION=19.8.6-spare.2
ARG OMP_SHA256_amd64=55595a6dc61dbb322da3502de9488950be5b0267913ffa0851e622d9d7882156
ARG OMP_SHA256_arm64=87aa29e8ca082622bb552bb355f8b013a91d7ccb3b3eafe6b60b6a54d85cf42e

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
ARG TARGETARCH
ARG GNU_ARCH_amd64
ARG GNU_ARCH_arm64
ARG NODE_ARCH_amd64
ARG NODE_ARCH_arm64
ARG BUN_ARCH_amd64
ARG BUN_ARCH_arm64
ARG SSM_ARCH_amd64
ARG SSM_ARCH_arm64
ARG GH_VERSION
ARG GH_SHA256_amd64
ARG GH_SHA256_arm64
ARG JUST_VERSION
ARG JUST_SHA256_amd64
ARG JUST_SHA256_arm64
ARG BUN_VERSION
ARG BUN_SHA256_amd64
ARG BUN_SHA256_arm64
ARG NODE_VERSION
ARG NODE_SHA256_amd64
ARG NODE_SHA256_arm64
ARG SOPS_VERSION
ARG SOPS_SHA256_amd64
ARG SOPS_SHA256_arm64
ARG YQ_VERSION
ARG YQ_SHA256_amd64
ARG YQ_SHA256_arm64
ARG UV_VERSION
ARG UV_SHA256_amd64
ARG UV_SHA256_arm64
ARG ONNXRUNTIME_VERSION
ARG ONNXRUNTIME_SHA256_amd64
ARG ONNXRUNTIME_SHA256_arm64
ARG RTK_VERSION
ARG RTK_PROXY_SHA256_amd64
ARG RTK_PROXY_SHA256_arm64
ARG AWSCLI_VERSION
ARG AWSCLI_SHA256_amd64
ARG AWSCLI_SHA256_arm64
ARG SSM_PLUGIN_VERSION
ARG SSM_PLUGIN_SHA256_amd64
ARG SSM_PLUGIN_SHA256_arm64
ARG OP_VERSION
ARG OP_SHA256_amd64
ARG OP_SHA256_arm64
ARG SESAME_VERSION
ARG SESAME_SHA256_amd64
ARG SESAME_SHA256_arm64
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl unzip xz-utils \
 && rm -rf /var/lib/apt/lists/*
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
# pin <NAME>: the value of <NAME>_<TARGETARCH>.
RUN case ${TARGETARCH:-} in amd64 | arm64) ;; *) echo "no pins for TARGETARCH '${TARGETARCH:-}' (amd64, arm64)" >&2; exit 1 ;; esac; \
    pin() { local n="$1_$TARGETARCH"; [ -n "${!n:-}" ] || { echo "no $n" >&2; return 1; }; printf %s "${!n}"; }; \
    dl() { curl -fsSL --retry 3 -o "$1" "$2"; echo "$(pin "$3")  $1" | sha256sum -c - >/dev/null; }; \
    GNU_ARCH=$(pin GNU_ARCH) NODE_ARCH=$(pin NODE_ARCH) BUN_ARCH=$(pin BUN_ARCH) SSM_ARCH=$(pin SSM_ARCH); \
    mkdir -p /out/usr/local/bin /out/usr/local/node /out/opt/overlord/lib /out/deb /t; cd /t; \
    dl gh.tgz "https://github.com/cli/cli/releases/download/v${GH_VERSION}/gh_${GH_VERSION}_linux_${TARGETARCH}.tar.gz" GH_SHA256; \
    tar -xzf gh.tgz --strip-components=2 -C /out/usr/local/bin "gh_${GH_VERSION}_linux_${TARGETARCH}/bin/gh"; \
    dl just.tgz "https://github.com/casey/just/releases/download/${JUST_VERSION}/just-${JUST_VERSION}-${GNU_ARCH}-unknown-linux-musl.tar.gz" JUST_SHA256; \
    tar -xzf just.tgz -C /out/usr/local/bin just; \
    dl bun.zip "https://github.com/oven-sh/bun/releases/download/bun-v${BUN_VERSION}/bun-linux-${BUN_ARCH}.zip" BUN_SHA256; \
    unzip -q bun.zip; install -m 0755 "bun-linux-${BUN_ARCH}/bun" /out/usr/local/bin/bun; ln -s bun /out/usr/local/bin/bunx; \
    dl node.txz "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz" NODE_SHA256; \
    tar -xJf node.txz --strip-components=1 -C /out/usr/local/node; \
    dl /out/usr/local/bin/sops "https://github.com/getsops/sops/releases/download/v${SOPS_VERSION}/sops-v${SOPS_VERSION}.linux.${TARGETARCH}" SOPS_SHA256; \
    dl /out/usr/local/bin/yq "https://github.com/mikefarah/yq/releases/download/v${YQ_VERSION}/yq_linux_${TARGETARCH}" YQ_SHA256; \
    dl /out/usr/local/bin/sesame "https://github.com/Les-Sherpas/sesame/releases/download/v${SESAME_VERSION}/sesame-linux-${TARGETARCH}" SESAME_SHA256; \
    dl uv.tgz "https://github.com/astral-sh/uv/releases/download/${UV_VERSION}/uv-${GNU_ARCH}-unknown-linux-gnu.tar.gz" UV_SHA256; \
    tar -xzf uv.tgz --strip-components=1 -C /out/usr/local/bin "uv-${GNU_ARCH}-unknown-linux-gnu/uv" "uv-${GNU_ARCH}-unknown-linux-gnu/uvx"; \
    dl ort.tgz "https://github.com/microsoft/onnxruntime/releases/download/v${ONNXRUNTIME_VERSION}/onnxruntime-linux-${BUN_ARCH}-${ONNXRUNTIME_VERSION}.tgz" ONNXRUNTIME_SHA256; \
    tar -xzf ort.tgz -O "onnxruntime-linux-${BUN_ARCH}-${ONNXRUNTIME_VERSION}/lib/libonnxruntime.so.${ONNXRUNTIME_VERSION}" > /out/opt/overlord/lib/libonnxruntime.so; \
    dl rtk.tgz "https://github.com/rtk-ai/rtk/releases/download/v${RTK_VERSION}/rtk-proxy-${GNU_ARCH}-unknown-linux-musl.tar.gz" RTK_PROXY_SHA256; \
    tar -xzf rtk.tgz -C /out/usr/local/bin rtk-proxy; \
    dl awscli.zip "https://awscli.amazonaws.com/awscli-exe-linux-${GNU_ARCH}-${AWSCLI_VERSION}.zip" AWSCLI_SHA256; \
    unzip -q awscli.zip; ./aws/install --install-dir /usr/local/aws-cli --bin-dir /out/usr/local/bin >/dev/null; \
    cp -a /usr/local/aws-cli /out/usr/local/aws-cli; \
    [[ $(/out/usr/local/bin/aws --version) == "aws-cli/${AWSCLI_VERSION} "* ]]; \
    dl ssm.deb "https://s3.amazonaws.com/session-manager-downloads/plugin/${SSM_PLUGIN_VERSION}/ubuntu_${SSM_ARCH}/session-manager-plugin.deb" SSM_PLUGIN_SHA256; \
    dpkg-deb -x ssm.deb ssm; \
    install -m 0755 ssm/usr/local/sessionmanagerplugin/bin/session-manager-plugin /out/usr/local/bin/session-manager-plugin; \
    [ "$(/out/usr/local/bin/session-manager-plugin --version)" = "$SSM_PLUGIN_VERSION" ]; \
    dl /out/deb/1password-cli.deb "https://downloads.1password.com/linux/debian/${TARGETARCH}/pool/main/1/1password-cli/1password-cli-${OP_VERSION}.${TARGETARCH}.deb" OP_SHA256; \
    chmod 0755 /out/usr/local/bin/*; rm -rf /t

# ---------------------------------------------------------------- server-base: everything but dist/ and the stack's files
FROM ${DEBIAN_IMAGE} AS server-base
ARG TARGETARCH
ARG GNU_ARCH_amd64
ARG GNU_ARCH_arm64
ARG OHMYZSH_COMMIT
ARG BW_VERSION
ARG PROXYD_SHA256_amd64
ARG PROXYD_SHA256_arm64
ARG VIGIE_SHA256_amd64
ARG VIGIE_SHA256_arm64
ARG OMP_VERSION
ARG OMP_SHA256_amd64
ARG OMP_SHA256_arm64
ARG REQUIRE_VENDOR=0
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
# The runtime set roles/base installed on the host: what overlordd, its backups and the agents' builds run.
# mariadb-client-core: the `mariadb`/`mysql` client alone (no dump tools, no Perl), for the production database
# through an SSM tunnel (docs/specs/2026-12-15-server-compose-stack.md §9).
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl wget git openssh-client rsync perl unzip zip xz-utils bzip2 file less jq ripgrep fd-find \
      age python3 procps psmisc iproute2 iputils-ping bind9-dnsutils util-linux sqlite3 tzdata tini socat \
      mariadb-client-core \
      build-essential cmake pkg-config libatomic1 libssl-dev \
      zsh fzf zsh-autosuggestions zsh-syntax-highlighting htop tmux \
 && ln -s /usr/bin/fdfind /usr/local/bin/fd \
 && rm -rf /var/lib/apt/lists/*
# The accounts (spec §3): fixed ids, so the host's files and these agree; docker/server/check-pins checks them
# (its plan lists them too: change both) against each other and the base image before any build.
RUN groupadd -g 1000 overlord && groupadd -g 2201 overlord-cdp \
 && useradd -u 1000 -g overlord -d /var/lib/overlord -M -s /usr/bin/zsh overlord \
 && useradd -r -u 2200 -g overlord-cdp -d /var/lib/overlord-chrome -M -s /usr/sbin/nologin overlord-chrome \
 && groupadd -g 2300 mimic && useradd -r -u 2300 -g mimic -d /var/lib/mimic -M -s /usr/sbin/nologin mimic \
 && groupadd -g 2400 caddy && useradd -r -u 2400 -g caddy -d /var/lib/caddy -M -s /usr/sbin/nologin caddy \
 && groupadd -g 2600 overlord-vault \
 && useradd -r -u 2600 -g overlord-vault -d /var/lib/overlord-vault -M -s /usr/sbin/nologin overlord-vault \
 && usermod -aG overlord-cdp overlord \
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

# The vendored releases of this architecture, those present (vendor/: docker/server/fetch-vendor), mounted for this step
# alone: no layer keeps vendor/, which may hold the other architecture's files too.
RUN --mount=type=bind,source=vendor,target=/tmp/vendor \
    pin() { local n="$1_$TARGETARCH"; [ -n "${!n:-}" ] || { echo "no $n" >&2; return 1; }; printf %s "${!n}"; }; \
    proxyd="proxyd-linux-${TARGETARCH}" vigie="vigie-$(pin GNU_ARCH)-unknown-linux-gnu.tar.gz" \
      omp="omp_${OMP_VERSION}_${TARGETARCH}.deb"; \
    cd /tmp/vendor; missing=; \
    if [ -f "$proxyd" ]; then \
      echo "$(pin PROXYD_SHA256)  $proxyd" | sha256sum -c - >/dev/null; install -m 0755 "$proxyd" /usr/bin/proxyd; \
    else missing="$missing proxyd"; fi; \
    if [ -f "$vigie" ]; then \
      echo "$(pin VIGIE_SHA256)  $vigie" | sha256sum -c - >/dev/null; \
      tar -xzf "$vigie" -C /usr/local/bin vigie vigied; \
    else missing="$missing vigie"; fi; \
    if [ -f "$omp" ]; then \
      echo "$(pin OMP_SHA256)  $omp" | sha256sum -c - >/dev/null; \
      apt-get update; apt-get install -y --no-install-recommends "/tmp/vendor/$omp"; rm -rf /var/lib/apt/lists/*; \
    else missing="$missing omp"; fi; \
    if [ -n "$missing" ]; then \
      [ "$REQUIRE_VENDOR" = 1 ] && { echo "vendor/ lacks:$missing (docker/server/fetch-vendor)" >&2; exit 1; }; \
      echo "left out:$missing" > /etc/overlord-server-incomplete; \
    fi

# ---------------------------------------------------------------- server
FROM server-base AS server
# The release's /opt/overlord (dist/), and the stack's own files.
COPY dist/ /opt/overlord/
COPY setup entrypoint overlord-stack renumber-accounts daemon-settings.py vigie-pair.py vigie-seed.py \
     overlord-vault-unlock /usr/local/lib/overlord-server/
COPY compose.yml Caddyfile shell/zshrc /usr/local/share/overlord-server/
# AdminAccessRole for the sessions (aws, jq, session-manager-plugin; op only without AWS_ADMIN_* in the env).
COPY bin/aws-admin-run bin/k3s-shell /usr/local/bin/
# A Mac node's helper side (docs/specs/2026-12-15-mac-node-compose.md), which its host script takes out of the image.
COPY mac-node/ /usr/local/share/overlord-mac-node/
RUN chmod 0755 /usr/local/lib/overlord-server/* /usr/local/bin/aws-admin-run /usr/local/bin/k3s-shell \
 && bash -n /usr/local/bin/aws-admin-run && bash -n /usr/local/bin/k3s-shell \
 && aws --version >/dev/null && session-manager-plugin --version >/dev/null && mysql --version >/dev/null \
 && test -x /opt/overlord/bin/overlord \
 && ln -s /opt/overlord/bin/overlord /usr/local/bin/overlord \
 && install -d -o overlord -g overlord -m 0750 /var/lib/overlord \
 && install -d -o overlord -g overlord -m 0700 /run/overlord-mac-helper \
 && install -d -o overlord-vault -g overlord-vault -m 0700 /var/lib/overlord-vault /run/overlord-vault-helper \
 && install -d -m 0755 /var/lib/mimic /var/lib/caddy /var/lib/overlord-chrome /run/overlord-chrome /etc/overlord

ENV PATH=/usr/local/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    OVERLORD_INSTALL_DIR=/opt/overlord \
    LANG=C.UTF-8
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/lib/overlord-server/entrypoint"]
CMD ["overlord"]

# ---------------------------------------------------------------- chrome
FROM server AS chrome
ARG TARGETARCH
ARG CHROME_VERSION
ARG CHROME_SHA256
RUN [ "$TARGETARCH" = amd64 ] || { echo "the chrome image is linux/amd64 only (Chrome ships no linux arm64 deb), not $TARGETARCH" >&2; exit 1; }; \
    curl -fsSL --retry 3 -o /tmp/chrome.deb \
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
