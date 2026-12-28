# The environment that builds and tests the Linux app. Only for local use: it is never published.
FROM fedora:45

COPY packages.txt /tmp/packages.txt
RUN dnf install -y --setopt=install_weak_deps=False $(grep -v '^#' /tmp/packages.txt) && dnf clean all

ARG RUST_VERSION
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN rustup-init -y --no-modify-path --profile minimal --default-toolchain "$RUST_VERSION" -c rustfmt -c clippy
# rust-toolchain.toml lists the targets of the Mac: this keeps rustup from downloading them here.
ENV RUSTUP_TOOLCHAIN=$RUST_VERSION PDFAPP_TARGET=/target
