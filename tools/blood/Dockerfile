# syntax=docker/dockerfile:1

# Blood 0.0.24 development image for ZeroDeck (`zerodeck-blood-dev:0.0.24`).
#
# Why 0.0.24:
#   `workspace.blood` pins `toolchain: "0.0.24"`. Blood is pre-alpha and moves quickly
#   (see docs/migration/zerodeck-blood-analysis.md, risk R1), so every build and worker
#   must run against this exact compiler release.
#
# Compiler tarball & SHA-256 (verified fail-closed before extraction):
#   blood-0.0.24-linux-x86_64.tar.gz
#   sha256: e17a873659d8efbc8b772a50fdfda5d4caa34918f03d69b7bbc519028aceda94
#
# Why Ubuntu 26.04 (pinned digest):
#   Blood requires Clang >= 16 to emit native code (the previous Debian bookworm-based
#   image only shipped Clang 14, so `blood build` and `blood test --engine native` could
#   not run). Ubuntu 26.04 ships Clang 21.1.8, lld 21.1.8, Python 3.14 (>= 3.10 for host
#   tests), OpenSSL 3.5.5, and glibc 2.43. Because the shipped `runtime` image is
#   `debian:bookworm-slim` (glibc 2.36, OpenSSL 3.0.22 exporting up to OPENSSL_3.0.9),
#   `tools/check-symbol-floor.sh` enforces the ABI floor (GLIBC <= 2.36 with DT_RELR,
#   OPENSSL <= 3.0.9, no GLIBCXX) using `readelf -V` on emitted release binaries
#   (measured on Blood 0.0.24: GLIBC_2.34 + GLIBC_ABI_DT_RELR, OPENSSL_3.0.0; re-measure on
#   each toolchain bump).
#   Blood 0.0.24's `std-store` references `cfgetispeed`/`cfgetospeed`, which Ubuntu 26.04's
#   glibc 2.43 resolves to GLIBC_2.42. The image therefore links through a pinned Debian
#   bookworm sysroot (the `glibc-sysroot` stage) selected by `BLOOD_CC`; `BLOOD_DIRECT_LD=0`
#   keeps Blood from bypassing that wrapper with direct `ld.lld`.
#
# How to re-pin when `workspace.blood`'s `toolchain` changes:
#   1. Update `BLOOD_VERSION` and `BLOOD_SHA256_AMD64` below (and the image tag in README).
#   2. Rebuild the image and confirm `blood --version` matches the new release vintage.
#   3. Run `blood pkg update` (updating `blood pkg lock` when packages are introduced) and
#      inspect the diff across the 43/44 TS files and `pkg/*` APIs (`pkg/http`, `pkg/tui`,
#      `pkg/verify`). Follow the checkpoint policy in
#      docs/migration/zerodeck-blood-analysis.md (if more than 2 modules break, defer).
#   4. Re-run `blood check`, `blood test --engine native`, `blood build`, and record the
#      new `ldd` output and `GLIBC_` symbol floor.

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS glibc-sysroot
RUN apt-get update && apt-get install -y --no-install-recommends \
        libc6-dev \
        libgcc-12-dev \
        libsodium-dev \
        libssl-dev \
        linux-libc-dev \
    && rm -rf /var/lib/apt/lists/*

FROM ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd

ARG BLOOD_VERSION=0.0.24
ARG BLOOD_SHA256_AMD64=e17a873659d8efbc8b772a50fdfda5d4caa34918f03d69b7bbc519028aceda94
ARG GH_VERSION=2.106.1
ARG GH_SHA256_AMD64=1bbab1a7006c882dcfb729ea48dd592958b0a681b38da26692018f941955266d
ARG GH_SHA256_ARM64=b661012cb007e5bb27ddc95946c1a4280d266f93af0c99cae7623b7480b72024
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

# Download and install Blood 0.0.24 with fail-closed SHA-256 verification (including share/migrations for blood rewrite --to).
RUN arch="$(dpkg --print-architecture)" \
    && case "${arch}" in \
        amd64) blood_arch="x86_64"; blood_sha="${BLOOD_SHA256_AMD64}" ;; \
        *) echo "Unsupported architecture for Blood ${BLOOD_VERSION}: ${arch}" >&2; exit 1 ;; \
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
    && if [ -f "${src_root}/LICENSE" ]; then install -m 0644 "${src_root}/LICENSE" /opt/blood/LICENSE; fi \
    && if [ -f "${src_root}/THIRD-PARTY-NOTICES.md" ]; then install -m 0644 "${src_root}/THIRD-PARTY-NOTICES.md" /opt/blood/THIRD-PARTY-NOTICES.md; fi \
    && chmod -R a+rX /opt/blood \
    && BLOOD_STD_STORE=/opt/blood/std-store /opt/blood/bin/blood --version \
    && clang --version | sed -n '1p' \
    && ld.lld --version | sed -n '1p' \
    && python3 --version \
    && ldd --version | sed -n '1p'

# Prebuilt gh CLI (pinned and verified fail-closed) for `gh attestation verify`.
RUN arch="$(dpkg --print-architecture)" \
    && case "${arch}" in \
        amd64) gh_arch="amd64"; gh_sha="${GH_SHA256_AMD64}" ;; \
        arm64) gh_arch="arm64"; gh_sha="${GH_SHA256_ARM64}" ;; \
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

# Login shells (`sh -lc`, `bash -l`) reset PATH via /etc/profile before sourcing profile.d.
RUN printf '%s\n' \
        'export BLOOD_STD_STORE=/opt/blood/std-store' \
        'case ":${PATH}:" in' \
        '  *:/opt/blood/bin:*) ;;' \
        '  *) export PATH="/opt/blood/bin:${PATH}" ;;' \
        'esac' \
        > /etc/profile.d/blood.sh \
    && chmod 0644 /etc/profile.d/blood.sh

# Provide unprivileged user `dev` (uid/gid 1000). Ubuntu 26.04 ships user `ubuntu` at 1000:1000.
RUN if getent passwd ubuntu >/dev/null && [ "$(id -u ubuntu)" = "${DEV_UID}" ]; then \
        usermod -l dev -d /home/dev -m ubuntu && groupmod -n dev ubuntu; \
    else \
        groupadd --non-unique --gid "${DEV_GID}" dev \
        && useradd --non-unique --uid "${DEV_UID}" --gid "${DEV_GID}" --create-home --shell /bin/bash dev; \
    fi \
    && mkdir -p /workspace \
    && chown "${DEV_UID}:${DEV_GID}" /workspace

ENV PATH=/opt/blood/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    BLOOD_STD_STORE=/opt/blood/std-store \
    BLOOD_CC=/opt/glibc-sysroot/bin/clang \
    BLOOD_DIRECT_LD=0

USER dev
WORKDIR /workspace
