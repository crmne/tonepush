# The image TonePush's checks and tests run in (Takt runs jobs in this
# devcontainer); never a production image. It holds the tools for jobs that
# need no display, GPU or device: clippy, rustfmt and the workspace's tests.
# The Ruby extension needs Ruby's headers and libclang for rb-sys. Builds for
# amd64 and arm64. Keep the toolchain in step with rust-toolchain.toml, and the
# packages with the GUI build dependencies in .github/workflows/ci.yml.
FROM rust:1.100.0-bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        libxkbcommon-dev libwayland-dev libgl1-mesa-dev \
        libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
        pkg-config ruby-dev libclang-dev \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add clippy rustfmt

WORKDIR /work
