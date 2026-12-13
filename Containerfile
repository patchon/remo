# The proxy's container image (CLAUDE.md, The container; docs/container.md).
#
# Built from committed source: `make image` builds a git archive of HEAD and
# passes the commit as REMO_COMMIT and REMO_COMMIT_DATE. Every stage is UBI
# 10, which registry.access.redhat.com serves without registration.
#
# Every RUN starts with set -euo pipefail, so the first command that fails,
# in a pipe too, stops the build, as does an unset variable. SHELL cannot
# set it once for all: podman ignores SHELL in the OCI images it builds by
# default.

# ── Versions and checksums ────────────────────────────────────────────────

# Every version and checksum the build takes. A stage names the ones it uses
# again, with no value, just before the step that uses them: an ARG above
# the first FROM is seen by FROM lines alone, and declared that late, a
# value changed here rebuilds only from its own step on.

# The base images, UBI 10.3, each pinned by the digest of its image index,
# which names every architecture's image. Change a tag and its digest
# together: the digest is what is pulled.
ARG REGISTRY=registry.access.redhat.com/ubi10
ARG UBI_TAG=10.3-1796883846
ARG UBI_SHA=ded6adfa7b51d83bb97f5584dca763f72f4a9c3aa2fb3a210f17c3195159ad07
ARG MICRO_TAG=10.3-1796805101
ARG MICRO_SHA=ac15ee06158c6e68d17dafba8725ffd865d06fa7f809e3ff62d87342d16709c5

# Rust at the toolchain make ci runs, installed by rustup-init, pinned by its
# version and, for each architecture, its SHA-256.
ARG RUST_TOOLCHAIN=1.99.1
ARG RUSTUP_VERSION=1.29.3
ARG SHA_X86_64=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG SHA_AARCH64=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282

# The wasm-pack that make all builds the wasm bundle with.
ARG WASM_PACK_VERSION=0.15.0

# The commit the image is built from and its date, which make image passes;
# left empty, the build names no commit.
ARG REMO_COMMIT=
ARG REMO_COMMIT_DATE=

# ── The build: the wasm bundle and the proxy, by make all ─────────────────

FROM ${REGISTRY}/ubi:${UBI_TAG}@sha256:${UBI_SHA} AS build

# Compilers and build tools: gcc for the proxy's C (aws-lc-rs), clang for
# ring's C on wasm32, lld, which .cargo/config.toml links with, and make
# with the tools it calls.
ARG PACKAGES="clang     \
              diffutils \
              findutils \
              gcc       \
              gcc-c++   \
              gzip      \
              lld       \
              make      \
              perl-core \
              tar"
RUN set -euo pipefail                                                   &&\
    dnf -y -v --setopt=install_weak_deps=0 --nodocs install ${PACKAGES} &&\
    dnf -v clean all

# Cargo and rustup under /opt, their binaries on PATH. Every cargo run is
# verbose, the ones make all starts included; its logs are plain, and it
# keeps no incremental state, which a build run once never reuses.
ENV CARGO_HOME=/opt/cargo     \
    CARGO_INCREMENTAL=0       \
    CARGO_TERM_COLOR=never    \
    CARGO_TERM_VERBOSE=true   \
    PATH=/opt/cargo/bin:$PATH \
    RUSTUP_HOME=/opt/rustup

# Rust from rustup: UBI's is 1.92, older than the workspace's rust-version,
# and has no wasm32 standard library. The rustup-init download runs only
# once it matches this architecture's SHA-256.
ARG RUST_TOOLCHAIN
ARG RUSTUP_VERSION
ARG SHA_X86_64
ARG SHA_AARCH64
RUN set -euo pipefail                                                   &&\
    arch="$(uname -m)"                                                  &&\
    case "${arch}" in                                                     \
      x86_64) sum="${SHA_X86_64}" ;;                                      \
      aarch64) sum="${SHA_AARCH64}" ;;                                    \
      *) echo "no rustup checksum for ${arch}"                          &&\
         exit 1 ;;                                                        \
    esac                                                                &&\
    url="https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}" &&\
    url="${url}/${arch}-unknown-linux-gnu/rustup-init"                  &&\
    curl -fv --proto '=https' --tlsv1.2 -o /tmp/rustup-init "${url}"    &&\
    echo "${sum}  /tmp/rustup-init" | sha256sum -c -                    &&\
    chmod -v +x /tmp/rustup-init                                        &&\
    /tmp/rustup-init -y -v --no-modify-path --profile minimal             \
        --default-toolchain "${RUST_TOOLCHAIN}"                           \
        --target wasm32-unknown-unknown                                 &&\
    rm -v /tmp/rustup-init

# The wasm-pack release named above, built from its locked sources; the
# crates it fetched are removed after.
ARG WASM_PACK_VERSION
RUN set -euo pipefail                                                    &&\
    cargo install -v --locked wasm-pack --version "${WASM_PACK_VERSION}" &&\
    rm -rf /opt/cargo/registry

# The source: under make image, a git archive of HEAD.
WORKDIR /src
COPY . .

# The wasm bundle and the proxy, the commit written into version.json.
ARG REMO_COMMIT
ARG REMO_COMMIT_DATE
RUN set -euo pipefail                   &&\
    make all REMO_COMMIT="${REMO_COMMIT}" \
        REMO_COMMIT_DATE="${REMO_COMMIT_DATE}"

# ── The runtime's packages: openssl for the page's certificate, libgcc ────

FROM ${REGISTRY}/ubi:${UBI_TAG}@sha256:${UBI_SHA} AS rootfs

# Installed into /rootfs alone, which the image copies onto ubi-micro,
# without dnf's cache and logs.
RUN set -euo pipefail                             &&\
    dnf -y -v --installroot=/rootfs --releasever=10 \
        --setopt=install_weak_deps=0 --nodocs       \
        install libgcc openssl                    &&\
    dnf -v --installroot=/rootfs clean all        &&\
    rm -rfv /rootfs/var/cache/dnf /rootfs/var/log/dnf*

# ── The image: ubi-micro, the proxy, its entrypoint ───────────────────────

FROM ${REGISTRY}/ubi-micro:${MICRO_TAG}@sha256:${MICRO_SHA}

# The runtime's packages, then the proxy and the script that starts it.
COPY --from=rootfs /rootfs/ /
COPY --from=build /src/target/release/remo-proxy /usr/local/bin/remo-proxy
COPY container/entrypoint.sh /usr/local/bin/remo-entrypoint

# Licences: AGPL-3.0-or-later for remo's own work, and the GPL version 3 for
# the original work's parts (CLAUDE.md, Releases).
COPY LICENSE LICENSE-GPL-3.0 /usr/share/licenses/remo/

# A user of its own, so the runtime names uid 1001 remo and not whatever
# the host calls it.
RUN set -euo pipefail                                                    &&\
    echo 'remo:x:1001:0:remo:/var/lib/remo:/sbin/nologin' >> /etc/passwd &&\
    mkdir -pv /var/lib/remo                                              &&\
    chown -v 1001:0 /var/lib/remo                                        &&\
    chmod -v 0770 /var/lib/remo

# The proxy runs as remo, its state in the volume, serving HTTPS on 8443
# unless REMO_LISTEN says otherwise (container/entrypoint.sh).
USER 1001
ENV HOME=/var/lib/remo \
    REMO_DATA=/var/lib/remo
VOLUME /var/lib/remo
EXPOSE 8443
ENTRYPOINT ["/usr/local/bin/remo-entrypoint"]

# What the image is, where its source is, its licences and its commit.
ARG REMO_COMMIT
LABEL org.opencontainers.image.title="remo"                                  \
      org.opencontainers.image.description="Remote Desktop in the browser"   \
      org.opencontainers.image.source="https://github.com/patchon/remo"      \
      org.opencontainers.image.licenses="AGPL-3.0-or-later AND GPL-3.0-only" \
      org.opencontainers.image.revision="${REMO_COMMIT}"
