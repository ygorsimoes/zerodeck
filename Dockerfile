# syntax=docker/dockerfile:1

# Stages:
#   blood             pinned Blood toolchain (tools/blood/toolchain.env) + Clang/lld 21 (Ubuntu 26.04)
#   toolchain / dev   Blood + Node/pnpm + lint/format tools used by `just` and CI
#   fuzz              dev image for seeded Blood fuzz campaigns
#   frontend-build    lightweight Node + pnpm tool image for local frontend builds
#   frontend-builder, browser-harness-builder, blood-builder
#                     release build of the frontend bundle and all 7 Blood app binaries
#   runtime           the hardened image that ships (5 runtime binaries; `docker compose up`, ghcr.io)
#
# Blood binaries are built on Ubuntu 26.04 (glibc 2.43, OpenSSL 3.5.5) with Clang 21 but linked
# through a pinned Debian bookworm sysroot (glibc 2.36, OpenSSL 3.0.22, libsodium 1.0.18) and gated
# by `zerodeck-policy symbol-floor` (GLIBC <= 2.36 with DT_RELR, OPENSSL <= 3.0.9, no GLIBCXX),
# matching `debian:bookworm-slim` and SteamOS. The pinned Blood std-store pulls
# cfgetispeed/cfgetospeed, which the host glibc 2.43 would version at GLIBC_2.42.

# Shared by the frontend and toolchain stages. The version matches package.json and the tarball
# digest matches tools/node-toolchain.env (both enforced by `just lint-infra`).
ARG PNPM_VERSION=12.29.0
ARG PNPM_SHA256=4548a52aa9ffc6cfe0e6c4f9cb3cd21a551743f2e9462bab8eb53de67a89c8d6

FROM node:26-bookworm-slim@sha256:91800df00693b328158b9ed5ed77eb28d63afdba500fed37789eed57dc17e214 AS node

# Lightweight frontend build tool image. `scripts/dev` uses this (~456 MB) instead of the full
# `dev` image (4.03 GB) to run the pnpm build, with the host pnpm store bind-mounted persistently
# at `/pnpm-store`:
#   build: docker build -f Dockerfile --target frontend-build -t zerodeck-frontend-build:local .
#   run:   docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp \
#            -v "$stage:/app" -v "${XDG_CACHE_HOME:-$HOME/.cache}/pnpm:/pnpm-store" \
#            zerodeck-frontend-build:local
# The default command installs `@zerodeck/frontend` dependencies and builds `frontend/dist`.
# Node tarball SHA-256 pins for user-space downloads live in tools/node-toolchain.env.
FROM node AS frontend-build
ARG PNPM_VERSION
ARG PNPM_SHA256
ARG NODE_VERSION=26.15.1
ARG NODE_SHA256_AMD64=382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae
ARG NODE_SHA256_ARM64=47740c479c839dec174bfffccda8207540211c4d33031759fa168472f2fa6420
# The local pnpm tarball is pinned by version and verified against PNPM_SHA256 below.
# hadolint ignore=DL3016
RUN test "$(node --version)" = "v${NODE_VERSION}" \
    && test "${#NODE_SHA256_AMD64}" -eq 64 && test "${#NODE_SHA256_ARM64}" -eq 64 \
    && case "${NODE_SHA256_AMD64}${NODE_SHA256_ARM64}" in *[!0-9a-f]*) exit 1 ;; esac \
    && test "${#PNPM_SHA256}" -eq 64 \
    && case "${PNPM_SHA256}" in *[!0-9a-f]*) exit 1 ;; esac \
    && pnpm_tarball="/tmp/pnpm-${PNPM_VERSION}.tgz" \
    && pnpm_sum="/tmp/pnpm-${PNPM_VERSION}.sha256" \
    && node -e 'fetch(process.argv[1]).then(r=>{if(!r.ok)process.exit(1);return r.arrayBuffer()}).then(b=>require("fs").writeFileSync(process.argv[2],Buffer.from(b)))' \
        "https://registry.npmjs.org/pnpm/-/pnpm-${PNPM_VERSION}.tgz" "${pnpm_tarball}" \
    && printf '%s  %s\n' "${PNPM_SHA256}" "${pnpm_tarball}" > "${pnpm_sum}" \
    && sha256sum -c "${pnpm_sum}" \
    && npm install --global --no-fund --no-audit "${pnpm_tarball}" \
    && rm -f "${pnpm_tarball}" "${pnpm_sum}" \
    && npm cache clean --force \
    && pnpm --version \
    && mkdir -p /pnpm-store \
    && chown node:node /pnpm-store
COPY tools/frontend-build.sh /usr/local/bin/frontend-build
RUN chmod 0755 /usr/local/bin/frontend-build
ENV PNPM_CONFIG_STORE_DIR=/pnpm-store \
    HOME=/tmp
USER node
WORKDIR /app
CMD ["/usr/local/bin/frontend-build"]

FROM ghcr.io/astral-sh/uv:0.14.0@sha256:63f073253f2826c7776cfd6072c08003422c4ada0ed87c7edc734ad2358f2c7f AS uv

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS glibc-sysroot
RUN apt-get update && apt-get install -y --no-install-recommends \
        libc6-dev \
        libgcc-12-dev \
        libsodium-dev \
        libssl-dev \
        linux-libc-dev \
    && rm -rf /var/lib/apt/lists/*

FROM ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd AS blood
COPY tools/blood/toolchain.env /tmp/blood-toolchain.env
SHELL ["/bin/bash", "-o", "pipefail", "-c"]

RUN apt-get update && apt-get install -y --no-install-recommends \
        binutils \
        ca-certificates \
        clang \
        curl \
        git \
        libc6-dev \
        libsodium-dev \
        libssl-dev \
        lld \
    && rm -rf /var/lib/apt/lists/*

# Pinned bookworm sysroot for linking: every absolute symlink is rewritten relative so no
# lookup can escape to the Ubuntu host glibc/OpenSSL.
COPY --from=glibc-sysroot /usr/include /opt/glibc-sysroot/usr/include
COPY --from=glibc-sysroot /usr/lib/x86_64-linux-gnu /opt/glibc-sysroot/usr/lib/x86_64-linux-gnu
COPY --from=glibc-sysroot /usr/lib/gcc /opt/glibc-sysroot/usr/lib/gcc
COPY --from=glibc-sysroot /usr/lib64 /opt/glibc-sysroot/usr/lib64
COPY tools/blood/glibc-sysroot-clang /opt/glibc-sysroot/bin/clang
RUN ln -s usr/lib /opt/glibc-sysroot/lib \
    && ln -s usr/lib64 /opt/glibc-sysroot/lib64 \
    && find /opt/glibc-sysroot -type l | while IFS= read -r link; do \
        target="$(readlink "$link")"; \
        case "$target" in \
            /*) resolved="$(realpath -m "/opt/glibc-sysroot$target")"; \
                ln -sfn "$(realpath --relative-to="$(dirname "$link")" "$resolved")" "$link" ;; \
        esac; \
    done \
    && test -z "$(find /opt/glibc-sysroot -type l -lname '/*' -print -quit)" \
    && chmod 0755 /opt/glibc-sysroot/bin/clang \
    && chmod -R a+rX /opt/glibc-sysroot

# Download and install Blood with fail-closed SHA-256 verification (including share/migrations for
# blood rewrite --to and share/guide for blood guide).
RUN set -eu; . /tmp/blood-toolchain.env; \
    arch="$(dpkg --print-architecture)" \
    && case "${arch}" in \
        amd64) blood_arch="x86_64"; blood_sha="${BLOOD_SHA256_AMD64}" ;; \
        arm64) echo "Blood ${BLOOD_VERSION} linux/arm64 native images are not supported yet: the pinned bookworm sysroot is x86_64-only; build on linux/amd64." >&2; exit 1 ;; \
        *) echo "Unsupported architecture for Blood ${BLOOD_VERSION}: ${arch} (only linux/amd64 native images are supported)" >&2; exit 1 ;; \
    esac \
    && tmp="$(mktemp -d)" \
    && trap 'rm -rf "${tmp}"' EXIT \
    && tarball="blood-${BLOOD_VERSION}-linux-${blood_arch}.tar.gz" \
    && curl -fsSL -o "${tmp}/${tarball}" \
        "https://github.com/anomalyco/blood/releases/download/v${BLOOD_VERSION}/${tarball}" \
    && echo "${blood_sha}  ${tmp}/${tarball}" | sha256sum -c - \
    && mkdir -p "${tmp}/extract" /opt/blood/bin \
    && tar -xzf "${tmp}/${tarball}" -C "${tmp}/extract" \
    && blood_bin="$(find "${tmp}/extract" -maxdepth 3 -type f -name blood | head -n 1)" \
    && test -n "${blood_bin}" \
    && src_root="$(dirname "${blood_bin}")" \
    && if [ "$(basename "${src_root}")" = "bin" ]; then src_root="$(dirname "${src_root}")"; fi \
    && install -m 0755 "${blood_bin}" /opt/blood/bin/blood \
    && test -d "${src_root}/std-store" \
    && cp -a "${src_root}/std-store" /opt/blood/std-store \
    && if [ -d "${src_root}/share/migrations" ]; then \
        mkdir -p /opt/blood/share/blood \
        && cp -a "${src_root}/share/migrations" /opt/blood/share/blood/migrations; \
    fi \
    && if [ -d "${src_root}/share/guide" ]; then \
        mkdir -p /opt/blood/share/blood \
        && cp -a "${src_root}/share/guide" /opt/blood/share/blood/guide; \
    fi \
    && if [ -f "${src_root}/LICENSE" ]; then install -m 0644 "${src_root}/LICENSE" /opt/blood/LICENSE; fi \
    && if [ -f "${src_root}/THIRD-PARTY-NOTICES.md" ]; then install -m 0644 "${src_root}/THIRD-PARTY-NOTICES.md" /opt/blood/THIRD-PARTY-NOTICES.md; fi \
    && chmod -R a+rX /opt/blood \
    && BLOOD_STD_STORE=/opt/blood/std-store /opt/blood/bin/blood --version \
    && clang --version | sed -n '1p' \
    && ld.lld --version | sed -n '1p' \
    && rm -f /tmp/blood-toolchain.env

RUN printf '%s\n' \
        'export BLOOD_STD_STORE=/opt/blood/std-store' \
        'case ":${PATH}:" in' \
        '  *:/opt/blood/bin:*) ;;' \
        '  *) export PATH="/opt/blood/bin:${PATH}" ;;' \
        'esac' \
        > /etc/profile.d/blood.sh \
    && chmod 0644 /etc/profile.d/blood.sh

ENV PATH=/opt/blood/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    BLOOD_STD_STORE=/opt/blood/std-store \
    BLOOD_CC=/opt/glibc-sysroot/bin/clang \
    BLOOD_DIRECT_LD=0

FROM blood AS toolchain
ARG TARGETARCH
ARG JUST_VERSION=1.59.0
ARG JUST_SHA256_AMD64=409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e
ARG JUST_SHA256_ARM64=23871b1702bfd550fb5f901778fd4290ecf2ee034a45a889fbe96d89b188086d
ARG GH_VERSION=2.106.1
ARG GH_SHA256_AMD64=1bbab1a7006c882dcfb729ea48dd592958b0a681b38da26692018f941955266d
ARG GH_SHA256_ARM64=b661012cb007e5bb27ddc95946c1a4280d266f93af0c99cae7623b7480b72024
ARG PNPM_VERSION
ARG PNPM_SHA256
ARG PYRIGHT_VERSION=1.1.414
ARG RUFF_VERSION=0.17.6
ARG PAGEFIND_VERSION=1.6.0
ARG PAGEFIND_SHA256_AMD64=004d40c9a644c995dadc42b8031196c6f17e7a6dacf9a6c15c63286dd6ead5f2
ARG PAGEFIND_SHA256_ARM64=ad286f25e3109a2c6c740bb46998f75e1eae93df41f64c4699f0c2bc8db101ce
SHELL ["/bin/bash", "-o", "pipefail", "-c"]

RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential \
        python3 \
        python3-venv \
        xz-utils \
    && rm -rf /var/lib/apt/lists/*

# Node.js + npm from the official image (same major as the frontend build), then pnpm and pyright.
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
# The local pnpm tarball is pinned by version and verified against PNPM_SHA256 below.
# hadolint ignore=DL3016
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && test "${#PNPM_SHA256}" -eq 64 \
    && case "${PNPM_SHA256}" in *[!0-9a-f]*) exit 1 ;; esac \
    && pnpm_tarball="/tmp/pnpm-${PNPM_VERSION}.tgz" \
    && pnpm_sum="/tmp/pnpm-${PNPM_VERSION}.sha256" \
    && node -e 'fetch(process.argv[1]).then(r=>{if(!r.ok)process.exit(1);return r.arrayBuffer()}).then(b=>require("fs").writeFileSync(process.argv[2],Buffer.from(b)))' \
        "https://registry.npmjs.org/pnpm/-/pnpm-${PNPM_VERSION}.tgz" "${pnpm_tarball}" \
    && printf '%s  %s\n' "${PNPM_SHA256}" "${pnpm_tarball}" > "${pnpm_sum}" \
    && sha256sum -c "${pnpm_sum}" \
    && npm install --global --no-fund --no-audit "${pnpm_tarball}" "pyright@${PYRIGHT_VERSION}" \
    && rm -f "${pnpm_tarball}" "${pnpm_sum}" \
    && npm cache clean --force

# ruff through uv, installed into a shared tool dir so every user can run it.
COPY --from=uv /uv /uvx /usr/local/bin/
RUN UV_TOOL_DIR=/opt/uv-tools UV_TOOL_BIN_DIR=/usr/local/bin UV_PYTHON_DOWNLOADS=never \
    uv tool install "ruff==${RUFF_VERSION}"

# Prebuilt just and gh, verified against SHA-256 digests pinned in this file (fail closed).
RUN case "${TARGETARCH:-amd64}" in \
        amd64) triple="x86_64-unknown-linux-musl"; just_sha="${JUST_SHA256_AMD64}"; gh_arch="amd64"; gh_sha="${GH_SHA256_AMD64}" ;; \
        arm64) triple="aarch64-unknown-linux-musl"; just_sha="${JUST_SHA256_ARM64}"; gh_arch="arm64"; gh_sha="${GH_SHA256_ARM64}" ;; \
        *) echo "Unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
    && tmp="$(mktemp -d)" \
    && curl -fsSL -o "${tmp}/just.tar.gz" \
        "https://github.com/casey/just/releases/download/${JUST_VERSION}/just-${JUST_VERSION}-${triple}.tar.gz" \
    && echo "${just_sha}  ${tmp}/just.tar.gz" | sha256sum -c - \
    && tar -xzf "${tmp}/just.tar.gz" -C /usr/local/bin just \
    && curl -fsSL -o "${tmp}/gh.tar.gz" \
        "https://github.com/cli/cli/releases/download/v${GH_VERSION}/gh_${GH_VERSION}_linux_${gh_arch}.tar.gz" \
    && echo "${gh_sha}  ${tmp}/gh.tar.gz" | sha256sum -c - \
    && tar -xzf "${tmp}/gh.tar.gz" -C /usr/local/bin --strip-components=2 \
        "gh_${GH_VERSION}_linux_${gh_arch}/bin/gh" \
    && rm -rf "${tmp}" \
    && just --version \
    && gh --version && ruff --version && pyright --version && pnpm --version

# Pagefind standalone indexer (MIT), verified against SHA-256 digests pinned in this file (fail
# closed). Pins live in tools/website-assets/pagefind.env and are synced by `just lint-infra`.
RUN case "${TARGETARCH:-amd64}" in \
        amd64) pagefind_arch="x86_64"; pagefind_sha="${PAGEFIND_SHA256_AMD64}" ;; \
        arm64) pagefind_arch="aarch64"; pagefind_sha="${PAGEFIND_SHA256_ARM64}" ;; \
        *) echo "Unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
    && tmp="$(mktemp -d)" \
    && curl -fsSL -o "${tmp}/pagefind.tar.gz" \
        "https://github.com/Pagefind/pagefind/releases/download/v${PAGEFIND_VERSION}/pagefind-v${PAGEFIND_VERSION}-${pagefind_arch}-unknown-linux-musl.tar.gz" \
    && echo "${pagefind_sha}  ${tmp}/pagefind.tar.gz" | sha256sum -c - \
    && tar -xzf "${tmp}/pagefind.tar.gz" -C "${tmp}" pagefind \
    && install -m 0755 "${tmp}/pagefind" /usr/local/bin/pagefind \
    && rm -rf "${tmp}" \
    && test "$(pagefind --version)" = "pagefind ${PAGEFIND_VERSION}"

# Day-to-day development image: `just <recipe>` runs here (see compose.yaml `dev`). The user takes
# the host UID/GID so files written into the bind-mounted checkout keep the right owner.
FROM toolchain AS dev
ARG DEV_UID=1000
ARG DEV_GID=1000
ARG PLAYWRIGHT_VERSION=1.66.1
RUN npm install --global --no-fund --no-audit "playwright@${PLAYWRIGHT_VERSION}" \
    && PLAYWRIGHT_BROWSERS_PATH=/ms-playwright playwright install --with-deps chromium \
    && chmod -R a+rX /ms-playwright
RUN dev_uid="${DEV_UID:-1000}"; dev_gid="${DEV_GID:-1000}"; \
    case "${dev_uid}:${dev_gid}" in \
        0:*|*:0) echo "warning: refusing DEV_UID/DEV_GID=0 for the unprivileged dev user; using 1000:1000 (pass --user 0:0 to run as root)" >&2; dev_uid=1000; dev_gid=1000 ;; \
        *[!0-9:]*|:*|*:) echo "error: DEV_UID and DEV_GID must be numeric (got ${DEV_UID}:${DEV_GID})" >&2; exit 1 ;; \
    esac; \
    if getent passwd ubuntu >/dev/null && [ "$(id -u ubuntu)" = "${dev_uid}" ]; then \
        usermod -l dev -d /home/dev -m ubuntu && groupmod -n dev ubuntu; \
    else \
        groupadd --non-unique --gid "${dev_gid}" dev \
        && useradd --non-unique --uid "${dev_uid}" --gid "${dev_gid}" --create-home --shell /bin/bash dev; \
    fi \
    && mkdir -p /workspace/.blood /workspace/node_modules /workspace/frontend/node_modules \
        /workspace/website/node_modules /home/dev/.cache/blood /home/dev/.local/share/pnpm \
    && chown -R "${dev_uid}:${dev_gid}" /workspace /home/dev
ENV HOME=/home/dev \
    PATH=/opt/blood/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    BLOOD_STD_STORE=/opt/blood/std-store \
    PLAYWRIGHT_BROWSERS_PATH=/ms-playwright \
    ZERODECK_IN_CONTAINER=1
USER dev
WORKDIR /workspace
CMD ["bash"]

# Fuzzing image: seeded Blood VM fuzz campaigns run in the same dev image (`blood test --fuzz`).
FROM dev AS fuzz

FROM node AS frontend-source
ARG PNPM_VERSION
ARG PNPM_SHA256
WORKDIR /app
# The local pnpm tarball is pinned by version and verified against PNPM_SHA256 below.
# hadolint ignore=DL3016
RUN test "${#PNPM_SHA256}" -eq 64 \
    && case "${PNPM_SHA256}" in *[!0-9a-f]*) exit 1 ;; esac \
    && pnpm_tarball="/tmp/pnpm-${PNPM_VERSION}.tgz" \
    && pnpm_sum="/tmp/pnpm-${PNPM_VERSION}.sha256" \
    && node -e 'fetch(process.argv[1]).then(r=>{if(!r.ok)process.exit(1);return r.arrayBuffer()}).then(b=>require("fs").writeFileSync(process.argv[2],Buffer.from(b)))' \
        "https://registry.npmjs.org/pnpm/-/pnpm-${PNPM_VERSION}.tgz" "${pnpm_tarball}" \
    && printf '%s  %s\n' "${PNPM_SHA256}" "${pnpm_tarball}" > "${pnpm_sum}" \
    && sha256sum -c "${pnpm_sum}" \
    && npm install --global --no-fund --no-audit "${pnpm_tarball}" \
    && rm -f "${pnpm_tarball}" "${pnpm_sum}" \
    && npm cache clean --force \
    && pnpm --version
COPY package.json pnpm-workspace.yaml pnpm-lock.yaml tsconfig.base.json ./
COPY frontend/package.json frontend/
COPY website/package.json website/
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --filter @zerodeck/frontend...
COPY frontend/ frontend/

FROM frontend-source AS frontend-builder
# Source maps are not shipped: they are ~81% of the bundle and only useful for local debugging.
RUN pnpm --dir frontend build \
    && find frontend/dist -type f -name '*.map' -delete \
    && test -z "$(find frontend/dist -type f -name '*.map' -print -quit)"

FROM frontend-source AS browser-harness-builder
RUN pnpm --dir frontend build:e2e

FROM scratch AS browser-harness
COPY --from=browser-harness-builder /app/frontend/dist-e2e/harness.js /app/frontend/e2e/e2e.html /

FROM blood AS blood-builder
WORKDIR /app
COPY workspace.blood package.lock VERSION ./
COPY apps/ apps/
COPY packages/ packages/
COPY tools/ tools/
COPY bench/ bench/
COPY contracts/ contracts/
RUN --mount=type=cache,target=/root/.cache/blood \
    blood pkg fetch
RUN --mount=type=cache,target=/root/.cache/blood \
    mkdir -p /app/out \
    && blood build --release --opt z daemon.main -o /app/out/zerodeckd \
    && blood build --release --opt z zerodeck_cli.main -o /app/out/zerodeck \
    && blood build --release --opt z controller.main -o /app/out/zerodeckctl \
    && blood build --release --opt z installer.main -o /app/out/zerodeck-install \
    && blood build --release --opt z recover.main -o /app/out/zerodeck-recover \
    && blood build --release --opt z release.main -o /app/out/zerodeck-release \
    && blood build --release --opt z signer.main -o /app/out/zerodeck-signer \
    && blood build --release --opt z policy.main -o /app/out/zerodeck-policy \
    && /app/out/zerodeck-policy symbol-floor \
        /app/out/zerodeckd \
        /app/out/zerodeck \
        /app/out/zerodeckctl \
        /app/out/zerodeck-install \
        /app/out/zerodeck-recover \
        /app/out/zerodeck-release \
        /app/out/zerodeck-signer

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS runtime
# x-zerodeck-start-version
ARG VERSION=0.1.0
# x-zerodeck-end
# The build identity is compiled into `zerodeckd` and recorded in the managed generation's
# `release.json`; the daemon refuses a generation whose manifest does not match. Local builds may
# omit it (the binary then embeds `dev`); release builds must pass an explicit value and set
# ZERODECK_REQUIRE_BUILD_ID=1 so an unset/placeholder identity can never be published.
ARG ZERODECK_BUILD_ID=dev
ARG ZERODECK_REQUIRE_BUILD_ID=0
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
LABEL org.opencontainers.image.title="ZeroDeck" \
      org.opencontainers.image.description="Performance-first, security-hardened Steam Deck plugin loader daemon" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.source="https://github.com/ygorsimoes/zerodeck"

RUN test -n "${ZERODECK_BUILD_ID}" \
    && if [[ "${ZERODECK_REQUIRE_BUILD_ID}" == "1" && "${ZERODECK_BUILD_ID}" == "dev" ]]; then \
        echo "error: release builds must set ZERODECK_BUILD_ID to a unique value" >&2; \
        exit 1; \
    fi \
    && apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates \
        libsodium23 \
        libssl3 \
        python3 \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 1000 zerodeck \
    && useradd --uid 1000 --gid 1000 --create-home --shell /usr/sbin/nologin zerodeck \
    && mkdir -p /usr/local/lib/zerodeck/bin /homebrew /run/zerodeck \
        /opt/zerodeck/python /opt/zerodeck/frontend \
    && chown -R zerodeck:zerodeck /homebrew /run/zerodeck /opt/zerodeck

COPY --from=blood-builder /app/out/zerodeckd /usr/local/bin/zerodeckd
COPY --from=blood-builder /app/out/zerodeckctl /usr/local/lib/zerodeck/bin/zerodeckctl
COPY --from=blood-builder /app/out/zerodeck /usr/local/bin/zerodeck
COPY --from=blood-builder /app/out/zerodeck-install /usr/local/lib/zerodeck/bin/zerodeck-install
COPY --from=blood-builder /app/out/zerodeck-recover /usr/local/lib/zerodeck/bin/zerodeck-recover
COPY hosts/python/zerodeck_py_host /opt/zerodeck/python/zerodeck_py_host
COPY --from=frontend-builder /app/frontend/dist /opt/zerodeck/frontend

ENV HOME=/home/zerodeck \
    UNPRIVILEGED_PATH=/homebrew \
    PRIVILEGED_PATH=/homebrew \
    PYTHONPATH=/opt/zerodeck/python \
    ZERODECK_FRONTEND_DIR=/opt/zerodeck/frontend \
    ZERODECK_VERSION=${VERSION} \
    ZERODECK_BUILD_ID=${ZERODECK_BUILD_ID} \
    SERVER_HOST=0.0.0.0 \
    ZERODECK_ALLOW_NON_LOOPBACK=1 \
    SERVER_PORT=1337

USER zerodeck
WORKDIR /homebrew
EXPOSE 1337
STOPSIGNAL SIGTERM

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/zerodeckd", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/zerodeckd"]
