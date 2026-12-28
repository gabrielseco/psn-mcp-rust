FROM rust:1-slim AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
# Compile the dependencies in their own layer, so a code change doesn't rebuild them.
RUN mkdir src && touch src/lib.rs && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked && rm -rf src
COPY src ./src
COPY build.rs ./
COPY database ./database
# Cargo compares timestamps: without this it could keep the placeholder build.
RUN touch src/lib.rs src/main.rs && cargo build --release --locked

FROM debian:stable-slim
WORKDIR /app
# Without these, no HTTPS request can be verified, so calls to Sony fail.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/psn-mcp ./psn-mcp
COPY entrypoint.sh ./entrypoint.sh
# SQLite lives here, on a volume when deployed.
RUN mkdir storage
ENV APP_ENV=production APP_DEBUG=false SERVER_HOST=0.0.0.0 APP_BASE_PATH=/app \
    DB_CONNECTION=sqlite DATABASE_URL="sqlite://storage/database.sqlite?mode=rwc"
EXPOSE 8000
CMD ["./entrypoint.sh"]
