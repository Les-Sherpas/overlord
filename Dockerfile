# syntax=docker/dockerfile:1.7
# Overlord's daemon and web app in one Linux image, built from this checkout:
#   docker/server/fetch-vendor omp      (once per omp pin: the Les Sherpas omp's private deb, into docker/server/vendor/)
#   docker compose up -d --build        (docker-compose.yml)
#
# The image holds `bin/overlord`, `web/dist` and `version.json` under $OVERLORD_INSTALL_DIR, plus the tools
# packaging/pins.lock names for Linux. The container is the supervisor (`restart: unless-stopped`); upgrade by
# rebuilding.

ARG DEBIAN=bookworm
ARG RUST_VERSION=1.100.1
# packaging/pins.lock's versions, as the Linux release assets carry them.
ARG BUN_VERSION=1.4.4
ARG GH_VERSION=2.106.0
ARG JUST_VERSION=1.59.0
# omp, the Les Sherpas fork: docker/server/Dockerfile's OMP_VERSION (pinned_installs checks they agree), whose deb
# docker/server/fetch-vendor downloads from the private Les-Sherpas/homebrew-tap release and checks against its sha256.
ARG OMP_VERSION=19.8.6-spare.4
ARG NODE_VERSION=26.13.1
ARG SOPS_VERSION=3.13.3
ARG YQ_VERSION=4.54.3
ARG UV_VERSION=0.13.10
# The local memory's ONNX Runtime (Microsoft's release build, glibc >= 2.28; overlord loads it at run time from
# <install dir>/lib): its archive's sha256 per architecture.
ARG ONNXRUNTIME_VERSION=1.32.0
ARG ONNXRUNTIME_SHA256_ARM64=81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939
ARG ONNXRUNTIME_SHA256_AMD64=bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503

# ---------------------------------------------------------------- tools: pinned release binaries, per architecture
# Downloads only: it runs on the build machine whatever the target, so an amd64 image builds on an arm64 Mac without
# emulation.
FROM --platform=$BUILDPLATFORM debian:${DEBIAN}-slim AS tools
ARG TARGETARCH
ARG BUILDARCH
ARG BUN_VERSION
ARG GH_VERSION
ARG JUST_VERSION
ARG OMP_VERSION
ARG NODE_VERSION
ARG SOPS_VERSION
ARG YQ_VERSION
ARG UV_VERSION
ARG ONNXRUNTIME_VERSION
ARG ONNXRUNTIME_SHA256_ARM64
ARG ONNXRUNTIME_SHA256_AMD64
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl unzip xz-utils \
 && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    case "$TARGETARCH" in \
      amd64) gh=amd64 just=x86_64 bun=x64 node=x64 uv=x86_64 ;; \
      arm64) gh=arm64 just=aarch64 bun=aarch64 node=arm64 uv=aarch64 ;; \
      *) echo "unsupported architecture $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    dl() { curl -fsSL --retry 3 -o "$1" "$2"; }; \
    mkdir -p /out/bin /tmp/t; cd /tmp/t; \
    dl gh.tgz "https://github.com/cli/cli/releases/download/v${GH_VERSION}/gh_${GH_VERSION}_linux_${TARGETARCH}.tar.gz"; \
    tar -xzf gh.tgz --strip-components=2 -C /out/bin "gh_${GH_VERSION}_linux_${TARGETARCH}/bin/gh"; \
    dl just.tgz "https://github.com/casey/just/releases/download/${JUST_VERSION}/just-${JUST_VERSION}-${just}-unknown-linux-musl.tar.gz"; \
    tar -xzf just.tgz -C /out/bin just; \
    dl bun.zip "https://github.com/oven-sh/bun/releases/download/bun-v${BUN_VERSION}/bun-linux-${bun}.zip"; \
    unzip -q bun.zip; install -m 0755 "bun-linux-${bun}/bun" /out/bin/bun; \
    case "$BUILDARCH" in amd64) bb=x64 ;; arm64) bb=aarch64 ;; *) echo "unsupported build architecture $BUILDARCH" >&2; exit 1 ;; esac; \
    dl bunb.zip "https://github.com/oven-sh/bun/releases/download/bun-v${BUN_VERSION}/bun-linux-${bb}.zip"; \
    unzip -q bunb.zip -d buildbun; install -D -m 0755 "buildbun/bun-linux-${bb}/bun" /out/build/bun; \
    dl /out/bin/sops "https://github.com/getsops/sops/releases/download/v${SOPS_VERSION}/sops-v${SOPS_VERSION}.linux.${TARGETARCH}"; \
    dl /out/bin/yq "https://github.com/mikefarah/yq/releases/download/v${YQ_VERSION}/yq_linux_${TARGETARCH}"; \
    dl uv.tgz "https://github.com/astral-sh/uv/releases/download/${UV_VERSION}/uv-${uv}-unknown-linux-gnu.tar.gz"; \
    tar -xzf uv.tgz --strip-components=1 -C /out/bin "uv-${uv}-unknown-linux-gnu/uv" "uv-${uv}-unknown-linux-gnu/uvx"; \
    dl node.txz "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${node}.tar.xz"; \
    mkdir -p /out/node; tar -xJf node.txz --strip-components=1 -C /out/node; \
    chmod 0755 /out/bin/*
RUN --mount=type=bind,source=docker/server/vendor,target=/tmp/vendor \
    set -eu; \
    deb="/tmp/vendor/omp_${OMP_VERSION}_${TARGETARCH}.deb"; \
    [ -f "$deb" ] || { echo "docker/server/vendor/ has no omp_${OMP_VERSION}_${TARGETARCH}.deb: run docker/server/fetch-vendor --arch ${TARGETARCH} omp" >&2; exit 1; }; \
    dpkg-deb -x "$deb" /tmp/omp; \
    install -m 0755 /tmp/omp/usr/bin/omp /out/bin/omp; \
    rm -rf /tmp/omp
RUN set -eu; \
    case "$TARGETARCH" in \
      amd64) ort=x64 sum="$ONNXRUNTIME_SHA256_AMD64" ;; \
      arm64) ort=aarch64 sum="$ONNXRUNTIME_SHA256_ARM64" ;; \
      *) echo "unsupported architecture $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    dir="onnxruntime-linux-${ort}-${ONNXRUNTIME_VERSION}"; \
    curl -fsSL --retry 3 -o /tmp/ort.tgz \
      "https://github.com/microsoft/onnxruntime/releases/download/v${ONNXRUNTIME_VERSION}/${dir}.tgz"; \
    echo "${sum}  /tmp/ort.tgz" | sha256sum -c -; \
    mkdir -p /out/lib; \
    tar -xzf /tmp/ort.tgz -O "${dir}/lib/libonnxruntime.so.${ONNXRUNTIME_VERSION}" > /out/lib/libonnxruntime.so; \
    rm /tmp/ort.tgz

# ---------------------------------------------------------------- build: the SPA, then the binary, cross-compiled
# Runs on the build machine and compiles for $TARGETARCH with the distribution's cross gcc, so `--platform linux/amd64`
# on an arm64 host (and the reverse) needs neither QEMU nor Rosetta. The SPA is architecture-independent.
FROM --platform=$BUILDPLATFORM debian:${DEBIAN} AS build
ARG RUST_VERSION
ARG TARGETARCH
ARG BUILDARCH
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:/usr/local/bun:$PATH \
    RUSTUP_TOOLCHAIN=${RUST_VERSION}
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential cmake pkg-config ca-certificates curl git unzip \
 && rm -rf /var/lib/apt/lists/*
# `RUSTUP_TOOLCHAIN` overrides rust-toolchain.toml, whose clippy/rust-analyzer components a build does not need.
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain ${RUST_VERSION}
# The target's triple and, when it is not the build machine's architecture, its cross toolchain. aws-lc-sys (rustls)
# compiles C for the target, so the cc crate is pointed at the cross compiler too.
RUN set -eu; \
    case "$TARGETARCH" in \
      amd64) triple=x86_64-unknown-linux-gnu; gnu=x86_64-linux-gnu; pkg=x86-64-linux-gnu ;; \
      arm64) triple=aarch64-unknown-linux-gnu; gnu=aarch64-linux-gnu; pkg=aarch64-linux-gnu ;; \
      *) echo "unsupported architecture $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    echo "$triple" > /triple; \
    rustup target add "$triple"; \
    if [ "$TARGETARCH" != "$BUILDARCH" ]; then \
      apt-get update; apt-get install -y --no-install-recommends "gcc-$pkg" "g++-$pkg" "libc6-dev-${TARGETARCH}-cross"; \
      rm -rf /var/lib/apt/lists/*; \
      up=$(echo "$triple" | tr 'a-z-' 'A-Z_'); lo=$(echo "$triple" | tr '-' '_'); \
      { echo "CARGO_TARGET_${up}_LINKER=$gnu-gcc"; echo "CC_${lo}=$gnu-gcc"; echo "CXX_${lo}=$gnu-g++"; \
        echo "AR_${lo}=$gnu-ar"; } > /cross.env; \
    else : > /cross.env; fi
# The build machine's own bun: the one in /out/bin is the target's.
COPY --from=tools /out/build/bun /usr/local/bun/bun
RUN ln -s bun /usr/local/bun/bunx
WORKDIR /src
COPY . .
RUN cd web && bun install --frozen-lockfile && bun run build
RUN --mount=type=cache,id=overlord-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=overlord-cargo-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=overlord-target-${TARGETARCH},target=/src/target \
    set -eu; \
    export $(cat /cross.env); triple=$(cat /triple); \
    cargo build --locked --release --target "$triple" -p overlord --bin overlord; \
    install -D -m 0755 "target/$triple/release/overlord" /out/bin/overlord; \
    version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1); \
    printf '{"version":"%s","tag":null,"commit":null}\n' "$version" > /out/version.json; \
    mkdir -p /out/web && cp -r web/dist /out/web/dist

# ---------------------------------------------------------------- runtime
FROM debian:${DEBIAN}-slim
ARG OVERLORD_UID=1000
ARG OVERLORD_GID=1000
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git openssh-client rsync perl unzip libatomic1 jq ripgrep fd-find age python3 procps tini tzdata \
 && ln -s "$(command -v fdfind)" /usr/local/bin/fd \
 && rm -rf /var/lib/apt/lists/* \
 && groupadd -o -g "$OVERLORD_GID" overlord \
 && useradd -m -u "$OVERLORD_UID" -g overlord -s /bin/bash overlord
COPY --from=tools /out/bin/ /usr/local/bin/
COPY --from=tools /out/node/ /usr/local/node/
COPY --from=tools /out/lib/ /opt/overlord/lib/
COPY --from=build /out/ /opt/overlord/
COPY docker/entrypoint.sh /usr/local/bin/
RUN ln -s /opt/overlord/bin/overlord /usr/local/bin/overlord \
 && chmod 0755 /usr/local/bin/entrypoint.sh \
 && mkdir -p /workspace && chown overlord:overlord /workspace

ENV HOME=/home/overlord \
    PATH=/usr/local/node/bin:/usr/local/bin:/usr/bin:/bin \
    OVERLORD_INSTALL_DIR=/opt/overlord \
    OVERLORD_ROOT=/home/overlord/.local/share/overlord \
    OVERLORD_STATE_DIR=/home/overlord/.local/state/overlord \
    OVERLORD_API_PORT=7380 \
    OVERLORD_API_HOST=0.0.0.0

USER overlord
WORKDIR /workspace
VOLUME ["/home/overlord"]
EXPOSE 7380
HEALTHCHECK --interval=30s --timeout=5s --start-period=40s --retries=3 \
  CMD curl -fsS http://127.0.0.1:7380/healthz >/dev/null || exit 1
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/entrypoint.sh"]
CMD ["overlord", "daemon"]
