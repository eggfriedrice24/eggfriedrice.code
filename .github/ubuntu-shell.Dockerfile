# The shell job of .github/workflows/ci.yml on a local machine: Ubuntu 24.04 (the
# ubuntu-latest image) with /usr/share world-writable as on the runner, zsh from apt, a
# non-root user with a home under /home, the pinned Rust toolchain and cargo-nextest.
# `just test-shell-ubuntu` builds it without a context (nothing is copied in) and runs
# the job's tests in it over the mounted checkout. The job takes its test binaries from
# the archive of CI's build job; the container builds the same binaries itself.

FROM ubuntu:24.04

ARG UID=1000
ARG GID=1000
ARG TOOLCHAIN
ARG NEXTEST

ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git pkg-config sudo \
    && rm -rf /var/lib/apt/lists/*

# The runner image makes everything under /usr/share world-writable when it is built
# (configure-system.sh in actions/runner-images), long before the job installs zsh. By
# then curl has put its zsh completion in /usr/share/zsh/vendor-completions, a
# directory of zsh's fpath, so that directory stays world-writable after zsh is
# installed, and compinit in Ubuntu's /etc/zsh/zshrc finds it insecure.
RUN chmod -R 777 /usr/share

# The shell job's own step: zsh, and tmux for the test that tmux keeps the paste mode
# of the plugin from the terminal.
RUN apt-get update && apt-get install -y zsh tmux && rm -rf /var/lib/apt/lists/*

# Ubuntu's own bubblewrap for `just test-sandbox-ubuntu`, owned by root and not setuid,
# as the sandbox probe requires. Upstream bwrap has --bind-fd and --ro-bind-fd from
# 0.10.0 on; Ubuntu 24.04's 0.9.0-1ubuntu0.3 has them as a backport (CVE-2024-42472),
# and efr needs no flag that came later (efr-sandbox's BWRAP_REQUIRED_FLAGS). So CI
# tests the bwrap that Ubuntu users have; the development machine tests a newer one.
RUN apt-get update && apt-get install -y --no-install-recommends bubblewrap \
    && rm -rf /var/lib/apt/lists/* \
    && bwrap --version && bwrap --help | grep -q -- '--bind-fd'

# ss and ip for the network view tests of `just test-sandbox-ubuntu`, which require
# them. The runner image has iproute2; the base image does not.
RUN apt-get update && apt-get install -y --no-install-recommends iproute2 \
    && rm -rf /var/lib/apt/lists/* \
    && ss --version && ip -V

# python3 for the tests that run a Python script, which skip without it. The runner
# image has it; the base image does not, so the tests skipped here and ran only in CI.
RUN apt-get update && apt-get install -y --no-install-recommends python3 \
    && rm -rf /var/lib/apt/lists/* \
    && python3 --version

# The image's own user holds uid 1000; the runner user takes the host's ids instead,
# so the files it writes into the mounted checkout and caches belong to the host user.
RUN if id ubuntu >/dev/null 2>&1; then userdel -r ubuntu; fi \
    && if ! getent group "$GID" >/dev/null; then groupadd -g "$GID" runner; fi \
    && useradd -m -o -u "$UID" -g "$GID" -s /bin/bash runner \
    && echo 'runner ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/runner

USER runner
WORKDIR /home/runner
ENV PATH=/home/runner/.cargo/bin:$PATH

RUN test -n "$TOOLCHAIN" && test -n "$NEXTEST" \
    && curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none \
    && rustup toolchain install "$TOOLCHAIN" --profile minimal -c clippy,rustfmt \
    && rustup default "$TOOLCHAIN" \
    && curl -fsSL "https://get.nexte.st/$NEXTEST/linux" | tar -xzf - -C /home/runner/.cargo/bin
