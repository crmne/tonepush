#!/bin/bash
# Checks that both installers, the one-line docs/install and the source
# build's install.sh, install nothing on NixOS and print the flake lines.
#
#   packaging/test-install.sh
#
# Every command they could install with is a stub that records its call, so
# nothing on this machine changes. Linux only: both read os-release there.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/tonepush-test-install.XXXXXX")"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/bin"
for cmd in sudo cargo apt-get dnf zypper pacman pacman-key gpg rpm curl udevadm install nix nixos-rebuild; do
    printf '#!/bin/sh\necho "%s $*" >>"%s/calls"\n' "$cmd" "$work" >"$work/bin/$cmd"
    chmod +x "$work/bin/$cmd"
done
printf 'PRETTY_NAME="NixOS 26.05 (Yarara)"\nID=nixos\n' >"$work/os-release"

failed=0
check() {
    local name="$1"
    shift
    rm -f "$work/calls"
    local out status=0 bad=0
    out="$(env PATH="$work/bin:/usr/bin:/bin" HOME="$work/home" \
        TONEPUSH_OS_RELEASE="$work/os-release" "$@" 2>&1)" || status=$?
    local want
    for want in \
        "installs software from its configuration, so nothing was installed." \
        'inputs.tonepush.url = "github:crmne/tonepush";' \
        'environment.systemPackages = [ inputs.tonepush.packages.${pkgs.stdenv.hostPlatform.system}.default ];' \
        'services.udev.packages = [ inputs.tonepush.packages.${pkgs.stdenv.hostPlatform.system}.default ];' \
        "nix run github:crmne/tonepush" \
        "nix profile install github:crmne/tonepush" \
        "https://docs.tonepush.rocks/download/#nix"; do
        if [[ "$out" != *"$want"* ]]; then
            echo "FAIL $name: lacks $want" >&2
            bad=1
        fi
    done
    if [ "$status" = 0 ]; then
        echo "FAIL $name: exited 0" >&2
        bad=1
    fi
    if [ -s "$work/calls" ]; then
        echo "FAIL $name: ran $(cat "$work/calls")" >&2
        bad=1
    fi
    if [ "$bad" = 1 ]; then
        printf '%s\n' "$out" >&2
        failed=1
    else
        echo "ok $name"
    fi
}

check "docs/install" sh "$repo/docs/install"
check "docs/install --dry-run" sh "$repo/docs/install" --dry-run
check "install.sh" bash "$repo/install.sh"
check "install.sh --cli-only" bash "$repo/install.sh" --cli-only

exit "$failed"
