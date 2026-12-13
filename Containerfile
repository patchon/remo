# The proxy's container image (CLAUDE.md, The container; docs/container.md).
#
# Built from committed source: `make image` builds a git archive of HEAD and
# passes the commit as REMO_COMMIT and REMO_COMMIT_DATE. Every stage is UBI
# 10, which registry.access.redhat.com serves without registration.

ARG UBI=registry.access.redhat.com/ubi10

# ── The build: the wasm bundle and the proxy, by make all ─────────────────

FROM ${UBI}/ubi:latest AS build

# gcc for the proxy's C (aws-lc-rs), clang for ring's C on wasm32, and lld,
# which .cargo/config.toml links with.
RUN dnf -y --setopt=install_weak_deps=0 --nodocs install \
        gcc gcc-c++ clang lld make perl-core tar gzip findutils diffutils && \
    dnf clean all

ENV RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    PATH=/opt/cargo/bin:$PATH \
    CARGO_TERM_COLOR=never \
    CARGO_INCREMENTAL=0

# Rust comes from rustup, at the toolchain make ci runs: UBI's is 1.92, older
# than the workspace's rust-version, and has no wasm32 standard library.
# rustup-init is pinned by its version and, for each architecture, its
# SHA-256.
ARG RUST_TOOLCHAIN=1.99.1
ARG RUSTUP_VERSION=1.29.3
ARG SHA_X86_64=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG SHA_AARCH64=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
RUN arch="$(uname -m)" && \
    case "${arch}" in \
      x86_64) sum="${SHA_X86_64}" ;; \
      aarch64) sum="${SHA_AARCH64}" ;; \
      *) echo "no rustup checksum for ${arch}"; exit 1 ;; \
    esac && \
    url="https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}" && \
    url="${url}/${arch}-unknown-linux-gnu/rustup-init" && \
    curl --proto '=https' --tlsv1.2 -sSfo /tmp/rustup-init "${url}" && \
    echo "${sum}  /tmp/rustup-init" | sha256sum -c - && \
    chmod +x /tmp/rustup-init && \
    /tmp/rustup-init -y --no-modify-path --profile minimal \
        --default-toolchain "${RUST_TOOLCHAIN}" \
        --target wasm32-unknown-unknown && \
    rm /tmp/rustup-init

ARG WASM_PACK_VERSION=0.15.0
RUN cargo install --locked wasm-pack --version "${WASM_PACK_VERSION}" && \
    rm -rf /opt/cargo/registry

WORKDIR /src
COPY . .

ARG REMO_COMMIT=
ARG REMO_COMMIT_DATE=
RUN make all REMO_COMMIT="${REMO_COMMIT}" \
        REMO_COMMIT_DATE="${REMO_COMMIT_DATE}"

# ── The runtime's packages: openssl for the page's certificate, libgcc ────

FROM ${UBI}/ubi:latest AS rootfs

RUN dnf -y --installroot=/rootfs --releasever=10 \
        --setopt=install_weak_deps=0 --nodocs \
        install openssl libgcc && \
    dnf --installroot=/rootfs clean all && \
    rm -rf /rootfs/var/cache/dnf /rootfs/var/log/dnf*

# ── The image: ubi-micro, the proxy, its entrypoint ───────────────────────

FROM ${UBI}/ubi-micro:latest

ARG REMO_COMMIT=
COPY --from=rootfs /rootfs/ /
COPY --from=build /src/target/release/remo-proxy /usr/local/bin/remo-proxy
COPY container/entrypoint.sh /usr/local/bin/remo-entrypoint

# remo's own licences: AGPL-3.0-or-later, and the GPL version 3 of the
# original work's parts (CLAUDE.md, Releases).
COPY LICENSE LICENSE-GPL-3.0 /usr/share/licenses/remo/

# A user of its own, so the runtime names uid 1001 remo and not whatever
# the host calls it.
RUN echo 'remo:x:1001:0:remo:/var/lib/remo:/sbin/nologin' >> /etc/passwd && \
    mkdir -p /var/lib/remo && \
    chown 1001:0 /var/lib/remo && \
    chmod 0770 /var/lib/remo

USER 1001
ENV REMO_DATA=/var/lib/remo \
    HOME=/var/lib/remo
VOLUME /var/lib/remo
EXPOSE 8443
ENTRYPOINT ["/usr/local/bin/remo-entrypoint"]

LABEL org.opencontainers.image.title="remo" \
      org.opencontainers.image.description="Remote Desktop in the browser" \
      org.opencontainers.image.source="https://github.com/patchon/remo" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later AND GPL-3.0-only" \
      org.opencontainers.image.revision="${REMO_COMMIT}"
