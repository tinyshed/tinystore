# The toolchains the port and the Rust it is measured against share: one
# Debian, one clang, Rust as rust-toolchain.toml pins it, Blood pinned by its
# release's checksums.
FROM rust:1.100
RUN apt-get update && apt-get install -y --no-install-recommends clang lld llvm python3 sqlite3 time linux-perf hyperfine && rm -rf /var/lib/apt/lists/*
ARG BLOOD=0.0.21
RUN set -eu; cd /tmp; base=https://github.com/anomalyco/blood/releases/download/v$BLOOD; a=blood-$BLOOD-linux-x86_64.tar.gz; \
    curl -fsSLO $base/$a; curl -fsSLO $base/SHA256SUMS.txt; grep "  $a\$" SHA256SUMS.txt | sha256sum -c -; \
    mkdir -p /opt/blood; tar -xzf $a -C /opt/blood; rm $a SHA256SUMS.txt; ls /opt/blood; /opt/blood/blood --version
ENV PATH=/opt/blood:$PATH
RUN rustup component add clippy rustfmt; clang --version; rustc --version