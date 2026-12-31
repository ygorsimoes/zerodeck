# syntax=docker/dockerfile:1

# Blood development image for ZeroDeck (`zerodeck-blood-dev:<version>`, tag derived from the pin).
#
# Why the pin:
#   `workspace.blood` and `tools/blood/toolchain.env` pin one exact Blood compiler release.
#   Blood is pre-alpha and moves quickly, so every build and worker must run against this exact
#   compiler release. Bump it with `just blood-upgrade <version>`; `just lint-infra` verifies
#   every consumer reads the pin.
#
# Compiler tarball & SHA-256 (verified fail-closed before extraction):
#   values come from `tools/blood/toolchain.env`, copied into the build context as
#   /tmp/blood-toolchain.env and sourced by the install RUN below.
#
# Why Ubuntu 26.04 (pinned digest):
#   Blood requires Clang >= 16 to emit native code (the previous Debian bookworm-based
#   image only shipped Clang 14, so `blood build` and `blood test --engine native` could
#   not run). Ubuntu 26.04 ships Clang 21.1.8, lld 21.1.8, Python 3.14 (>= 3.10 for host
#   tests), OpenSSL 3.5.5, and glibc 2.43. Because the shipped `runtime` image is
#   `debian:bookworm-slim` (glibc 2.36, OpenSSL 3.0.22 exporting up to OPENSSL_3.0.9),
#   `tools/check-symbol-floor.sh` enforces the ABI floor (GLIBC <= 2.36 with DT_RELR,
#   OPENSSL <= 3.0.9, no GLIBCXX) using `readelf -V` on emitted release binaries
#   (measured on the pinned release: GLIBC_2.34 + GLIBC_ABI_DT_RELR, OPENSSL_3.0.0; re-measure
#   on each toolchain bump).
#   The pinned release's `std-store` references `cfgetispeed`/`cfgetospeed`, which Ubuntu
#   26.04's glibc 2.43 resolves to GLIBC_2.42. The image therefore links through a pinned
#   Debian bookworm sysroot (the `glibc-sysroot` stage) selected by `BLOOD_CC`;
#   `BLOOD_DIRECT_LD=0` keeps Blood from bypassing that wrapper with direct `ld.lld`.
#
# How to re-pin:
#   Run `just blood-upgrade <version>` (see `tools/blood/README.md`), rebuild the image and
#   confirm `blood --version` matches the new release vintage, then run `blood pkg update` and
#   re-verify `blood check`, `blood test --engine native`, `blood build`, `ldd`, and the
#   `GLIBC_` symbol floor.

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS glibc-sysroot
RUN apt-get update && apt-get install -y --no-install-recommends \
        libc6-dev \
        libgcc-12-dev \
        libsodium-dev \
        libssl-dev \
        linux-libc-dev \
    && rm -rf /var/lib/apt/lists/*

FROM ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd AS blood-base

COPY toolchain.env /tmp/blood-toolchain.env

ARG DEV_UID=1000
ARG DEV_GID=1000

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
        python3 \
        xz-utils \
    && rm -rf /var/lib/apt/lists/*

# Pinned bookworm sysroot for linking: every absolute symlink is rewritten relative so no
# lookup can escape to the Ubuntu host glibc/OpenSSL.
COPY --from=glibc-sysroot /usr/include /opt/glibc-sysroot/usr/include
COPY --from=glibc-sysroot /usr/lib/x86_64-linux-gnu /opt/glibc-sysroot/usr/lib/x86_64-linux-gnu
COPY --from=glibc-sysroot /usr/lib/gcc /opt/glibc-sysroot/usr/lib/gcc
COPY --from=glibc-sysroot /usr/lib64 /opt/glibc-sysroot/usr/lib64
COPY glibc-sysroot-clang /opt/glibc-sysroot/bin/clang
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

# Download and install Blood with fail-closed SHA-256 verification (including share/migrations for blood rewrite --to and share/guide for blood guide).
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
    && python3 --version \
    && ldd --version | sed -n '1p' \
    && rm -f /tmp/blood-toolchain.env

# Login shells (`sh -lc`, `bash -l`) reset PATH via /etc/profile before sourcing profile.d.
RUN printf '%s\n' \
        'export BLOOD_STD_STORE=/opt/blood/std-store' \
        'case ":${PATH}:" in' \
        '  *:/opt/blood/bin:*) ;;' \
        '  *) export PATH="/opt/blood/bin:${PATH}" ;;' \
        'esac' \
        > /etc/profile.d/blood.sh \
    && chmod 0644 /etc/profile.d/blood.sh

# Provide unprivileged user `dev` (uid/gid 1000 unless a non-root host UID/GID is passed).
# Root is never accepted for the image's `dev` user: run privileged steps with `--user 0:0`.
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
    && mkdir -p /workspace \
    && chown "${dev_uid}:${dev_gid}" /workspace

ENV PATH=/opt/blood/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    BLOOD_STD_STORE=/opt/blood/std-store \
    BLOOD_CC=/opt/glibc-sysroot/bin/clang \
    BLOOD_DIRECT_LD=0

USER dev
WORKDIR /workspace

# Release-only variant: adds the pinned gh CLI (`gh attestation verify` in provenance/signing
# jobs). The default image (`dev`, below) omits gh to keep contributor downloads smaller.
FROM blood-base AS release
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG GH_VERSION=2.106.1
ARG GH_SHA256_AMD64=1bbab1a7006c882dcfb729ea48dd592958b0a681b38da26692018f941955266d
ARG GH_SHA256_ARM64=b661012cb007e5bb27ddc95946c1a4280d266f93af0c99cae7623b7480b72024
USER root
RUN arch="$(dpkg --print-architecture)" \
    && case "${arch}" in \
        amd64) gh_arch="amd64"; gh_sha="${GH_SHA256_AMD64}" ;; \
        arm64) echo "gh linux/arm64 is not built into this image yet (linux/amd64 only)" >&2; exit 1 ;; \
        *) echo "Unsupported architecture for gh: ${arch}" >&2; exit 1 ;; \
    esac \
    && tmp="$(mktemp -d)" \
    && trap 'rm -rf "${tmp}"' EXIT \
    && curl -fsSL -o "${tmp}/gh.tar.gz" \
        "https://github.com/cli/cli/releases/download/v${GH_VERSION}/gh_${GH_VERSION}_linux_${gh_arch}.tar.gz" \
    && echo "${gh_sha}  ${tmp}/gh.tar.gz" | sha256sum -c - \
    && tar -xzf "${tmp}/gh.tar.gz" -C /usr/local/bin --strip-components=2 \
        "gh_${GH_VERSION}_linux_${gh_arch}/bin/gh" \
    && gh --version
USER dev

# Default final stage: the slim contributor image without gh.
FROM blood-base AS dev
