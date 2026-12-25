#!/usr/bin/env bash
# Builds the Rust library for Android and puts it where Gradle packages it.
# Needs cargo-ndk (cargo install cargo-ndk) and an NDK; set ANDROID_NDK_HOME,
# or the newest NDK under the Android SDK is used.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
    sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
    ANDROID_NDK_HOME="$(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -1)"
    export ANDROID_NDK_HOME
fi
if [ ! -d "${ANDROID_NDK_HOME:-/nonexistent}" ]; then
    echo "no Android NDK found: set ANDROID_NDK_HOME" >&2
    exit 1
fi

# The pinned compiler needs the Android targets; adding them again is free.
if command -v rustup >/dev/null 2>&1; then
    rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android >/dev/null
fi

profile="${1:-release}"
flags=()
[ "$profile" = "release" ] && flags+=(--release)

# 16 KB pages, so the library loads on devices that use them.
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"

cargo ndk \
    --target arm64-v8a --target armeabi-v7a --target x86_64 \
    --platform 26 \
    --output-dir android/app/src/main/jniLibs \
    build -p notsyncing-android "${flags[@]}"
