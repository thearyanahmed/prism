# build stage
FROM rust:1.83-slim AS builder

WORKDIR /app

# install build dependencies
RUN apt-get update && apt-get install -y pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*

# copy manifests
COPY Cargo.toml Cargo.lock* ./

# create dummy main to cache dependencies
RUN mkdir src && echo "fn main() {}" > src/main.rs
RUN cargo build --release && rm -rf src

# copy source and build
COPY src ./src
RUN touch src/main.rs && cargo build --release

# runtime stage
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y ca-certificates && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/prism /app/prism

ENV PORT=8080
EXPOSE 8080

CMD ["/app/prism"]
