#!/usr/bin/env bash
# Stamps a version on the whole project.
#
# The workspace version in Cargo.toml is the only place a version is written
# down: every crate inherits it, both executables report it, and the Android
# build reads its versionName and versionCode from it. The release pipeline
# runs this with the version taken from the tag, so a tag is all a release
# needs.
#
# Usage: scripts/set-version.sh 0.2.0        (or 0.2.0-rc.1)
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:-}"
version="${version#v}"
# No leading zeros, and a suffix made of non-empty parts between dots, which
# is what Cargo will accept.
number='(0|[1-9][0-9]*)'
part='(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*)'
if ! [[ "$version" =~ ^$number\.$number\.$number(-$part(\.$part)*)?$ ]]; then
    echo "usage: $0 MAJOR.MINOR.PATCH[-PRERELEASE]   (got '${1:-}')" >&2
    exit 2
fi
# Android packs the three numbers into one integer: two digits each for
# minor and patch, and what is left for major.
if [ "${#BASH_REMATCH[1]}" -gt 4 ] || [ "${#BASH_REMATCH[2]}" -gt 2 ] || [ "${#BASH_REMATCH[3]}" -gt 2 ]; then
    echo "$0: major must be below 10000, and minor and patch below 100" >&2
    exit 2
fi

# Rewrite the first top-level `version = "..."` line, which is the one under
# [workspace.package]. Done line by line so that it behaves the same with
# GNU tools, BSD tools and Git Bash on Windows.
tmp="$(mktemp)"
stamped=0
while IFS= read -r line || [ -n "$line" ]; do
    if [ "$stamped" -eq 0 ] && [[ "$line" =~ ^version\ =\ \" ]]; then
        printf 'version = "%s"\n' "$version"
        stamped=1
    else
        printf '%s\n' "$line"
    fi
done < Cargo.toml > "$tmp"
if [ "$stamped" -ne 1 ]; then
    rm -f "$tmp"
    echo "$0: no version line found in Cargo.toml" >&2
    exit 1
fi
cat "$tmp" > Cargo.toml
rm -f "$tmp"
echo "version set to $version"
