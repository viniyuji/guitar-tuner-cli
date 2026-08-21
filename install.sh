#!/bin/sh

set -eu

PROJECT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
TARGET_DIR="$PROJECT_DIR/target"
BINARY="$TARGET_DIR/release/tuner"
INSTALL_PATH="/usr/bin/tuner"

if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo is required to build tuner" >&2
    exit 1
fi

CARGO_TARGET_DIR="$TARGET_DIR" cargo build \
    --release \
    --manifest-path "$PROJECT_DIR/Cargo.toml"

if [ "$(id -u)" -eq 0 ]; then
    install -m 0755 "$BINARY" "$INSTALL_PATH"
elif command -v sudo >/dev/null 2>&1; then
    sudo install -m 0755 "$BINARY" "$INSTALL_PATH"
else
    echo "error: root privileges are required to install to $INSTALL_PATH" >&2
    exit 1
fi

echo "Installed tuner to $INSTALL_PATH"
