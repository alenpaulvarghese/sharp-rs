# Linux arm64 fuzzing image: libFuzzer with sanitizers is more reliable here than on macOS.
FROM --platform=linux/arm64 rust:1-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config curl ca-certificates \
 && rm -rf /var/lib/apt/lists/*
RUN rustup toolchain install nightly --profile minimal \
 && cargo +nightly install cargo-fuzz --version 0.13.2 --locked
