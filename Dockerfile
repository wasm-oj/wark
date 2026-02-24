FROM rust:1-bookworm AS builder

WORKDIR /app

RUN apt-get update \
  && apt-get install -y --no-install-recommends \
    ca-certificates \
    clang \
    llvm-dev \
    pkg-config \
    libssl-dev \
  && rm -rf /var/lib/apt/lists/*

COPY . .

RUN cargo build --release --locked --features cli --bin wark

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/wark /usr/local/bin/wark

ENTRYPOINT ["wark"]
CMD ["server"]
