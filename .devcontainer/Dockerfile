FROM mcr.microsoft.com/devcontainers/rust:2-1-trixie

ARG RUST_VERSION=1.100.1
ARG SQLX_CLI_VERSION=0.9.1
ARG CARGO_LLVM_COV_VERSION=0.9.4
ARG CARGO_AUDIT_VERSION=0.23.0

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        clang \
        curl \
        jq \
        libssl-dev \
        libwebp-dev \
        lld \
        pkg-config \
        postgresql-client \
    && rm -rf /var/lib/apt/lists/*

USER vscode

RUN rustup toolchain install "${RUST_VERSION}" \
        --profile default \
        --component rustfmt \
        --component clippy \
        --component llvm-tools-preview \
    && rustup default "${RUST_VERSION}"

RUN cargo install sqlx-cli \
        --version "${SQLX_CLI_VERSION}" \
        --no-default-features \
        --features rustls,postgres \
    && cargo install cargo-llvm-cov --version "${CARGO_LLVM_COV_VERSION}" --locked \
    && cargo install cargo-audit --version "${CARGO_AUDIT_VERSION}" --locked

USER root

# Instala Docker CLI oficial (Debian Trixie) e socat para Docker-outside-of-Docker
# compativel com Docker Rootless e Rootful
RUN install -m 0755 -d /etc/apt/keyrings \
    && curl -fsSL https://download.docker.com/linux/debian/gpg -o /etc/apt/keyrings/docker.asc \
    && chmod a+r /etc/apt/keyrings/docker.asc \
    && echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian trixie stable" \
        > /etc/apt/sources.list.d/docker.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        docker-ce-cli \
        docker-buildx-plugin \
        docker-compose-plugin \
        socat \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -f docker \
    && usermod -aG docker vscode

COPY .devcontainer/docker-init.sh /usr/local/share/docker-init.sh
RUN chmod +x /usr/local/share/docker-init.sh

ENTRYPOINT ["/usr/local/share/docker-init.sh"]
CMD ["sleep", "infinity"]
