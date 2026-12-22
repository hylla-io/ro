# The hushall-node image for the Docker bench. The node is built for Linux
# inside the first stage, so the computer that runs the bench needs no cross
# toolchain. Both base images are pinned by digest.
#
# Build from the repository root; Dockerfile.dockerignore keeps the context
# to the hushall crates and the lock file:
#   docker build --tag hushall-node:bench --file crates/hushall-node/bench/Dockerfile .

# rust:1.95.0-slim-bookworm, the toolchain rust-toolchain.toml names.
FROM rust:1.95.0-slim-bookworm@sha256:d7482085ff5b415f84dba5647ae71606650bdef00db7aeb69f4b3d170c3e4082 AS build
WORKDIR /src
COPY Cargo.lock ./
COPY crates/hushall-auth crates/hushall-auth
COPY crates/hushall crates/hushall
COPY crates/hushall-http crates/hushall-http
COPY crates/hushall-node crates/hushall-node
# A workspace of the four crates alone: they build with nothing else of the
# repository. Cargo keeps the versions the lock file holds and drops the
# rest of it.
RUN printf '[workspace]\nresolver = "2"\nmembers = ["crates/hushall-auth", "crates/hushall", "crates/hushall-http", "crates/hushall-node"]\n' > Cargo.toml \
    && cargo build --release --package hushall-node --bin hushall-node

# debian:bookworm-slim
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
COPY --from=build /src/target/release/hushall-node /usr/local/bin/hushall-node
RUN mkdir /state && chown 65532:65532 /state
USER 65532:65532
ENTRYPOINT ["hushall-node"]
