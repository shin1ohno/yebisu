#!/bin/sh
# Installs one exact release of yebisu-bell for this user (docs/bell-release.md):
#
#   sh install.sh --version 0.1.1-12 --sums SHA256 [--from URL|FOLDER] [--to FOLDER]
#
# --sums is the SHA-256 of the release's file SHA256SUMS. The release page shows
# it. One number covers the program of every system, so one command serves all
# hosts. Nothing is used before its checksum was compared.
#
# It writes to one folder (~/.local/bin), needs no other rights, and changes
# nothing when that program is already there. It never starts or stops anything.
set -eu

say() { printf '%s\n' "$*"; }
fail() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

usage() {
    say "usage: install.sh --version VERSION --sums SHA256 [--from URL|FOLDER] [--to FOLDER]"
}

has() { command -v "$1" >/dev/null 2>&1; }

sha256() {
    if has sha256sum; then
        sha256sum <"$1"
    else
        shasum -a 256 <"$1"
    fi | cut -d ' ' -f 1
}

# The names of the release's archives (scripts/bell/release.py).
target() {
    system=$(uname -s)
    machine=$(uname -m)
    # A shell under Rosetta calls an Apple silicon Mac x86_64.
    if [ "$system" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
        machine=arm64
    fi
    case "$system/$machine" in
    Linux/x86_64 | Linux/amd64) say x86_64-unknown-linux-musl ;;
    Linux/aarch64 | Linux/arm64) say aarch64-unknown-linux-musl ;;
    Darwin/arm64) say aarch64-apple-darwin ;;
    *) fail "there is no yebisu-bell for $system on $machine" ;;
    esac
}

# fetch NAME FILE
fetch() {
    case $from in
    http://* | https://*)
        if has curl; then
            curl --fail --silent --show-error --location --retry 3 \
                --connect-timeout 20 --max-time 900 --output "$2" "$from/$1"
        else
            wget -q -T 60 -O "$2" "$from/$1"
        fi
        ;;
    *) cp "$from/$1" "$2" ;;
    esac || fail "cannot get $1 from $from"
}

next_steps() {
    service="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/yebisu-bell.service"
    restart="systemctl --user restart yebisu-bell.service"
    if [ "$(uname -s)" = Darwin ]; then
        service="$HOME/Library/LaunchAgents/com.shin1ohno.yebisu-bell.plist"
        restart="launchctl kickstart -k gui/$(id -u)/com.shin1ohno.yebisu-bell"
    fi
    called=$to/yebisu-bell
    found=$(command -v yebisu-bell 2>/dev/null || true)
    if [ "$found" = "$called" ]; then
        called=yebisu-bell
    elif [ -n "$found" ]; then
        say "note: the shell finds another yebisu-bell first: $found"
    else
        say "note: $to is not in PATH"
    fi
    if [ ! -e "$service" ]; then
        say "next: $called service install"
    elif [ "$1" = new ]; then
        # `service install` leaves a running service alone when only the program
        # changed.
        say "next: $restart"
    else
        say "next: $called status"
    fi
}

# Everything is in functions, so half a script, from a cut-off download, does
# nothing.
main() {
    version='' sums='' from='' to=''
    while [ $# -gt 0 ]; do
        case $1 in
        --help | -h)
            usage
            exit 0
            ;;
        --version | --sums | --from | --to) [ $# -ge 2 ] || fail "$1 needs a value" ;;
        *) fail "unknown word: $1 (--help shows the use)" ;;
        esac
        case $1 in
        --version) version=$2 ;;
        --sums) sums=$2 ;;
        --from) from=$2 ;;
        --to) to=$2 ;;
        esac
        shift 2
    done
    case $version in
    [0-9]*) ;;
    *) fail "--version must name one exact release, such as 0.1.1-12" ;;
    esac
    case $version in
    *[!0-9A-Za-z.-]*) fail "--version must name one exact release, such as 0.1.1-12" ;;
    esac
    case $sums in
    *[!0-9a-f]*) sums='' ;;
    esac
    [ ${#sums} -eq 64 ] || fail "--sums must be the 64 digits (0-9, a-f) shown on the release page"
    [ -n "${HOME:-}" ] || fail "HOME is not set"
    to=${to:-$HOME/.local/bin}
    from=${from:-https://github.com/shin1ohno/yebisu/releases/download/bell-v$version}
    from=${from%/}
    has sha256sum || has shasum || fail "sha256sum or shasum is needed"
    case $from in
    http://* | https://*) has curl || has wget || fail "curl or wget is needed" ;;
    esac

    target=$(target)
    name=yebisu-bell-$version-$target
    work=$(mktemp -d)
    draft=''
    trap 'rm -rf "$work" ${draft:+"$draft"}' EXIT
    trap 'exit 1' HUP INT TERM

    fetch SHA256SUMS "$work/SHA256SUMS"
    [ "$(sha256 "$work/SHA256SUMS")" = "$sums" ] ||
        fail "SHA256SUMS is not the file --sums belongs to; nothing was installed"
    expected=$(awk -v name="$name.tar.gz" 'NF == 2 && $2 == name { print $1 }' "$work/SHA256SUMS")
    [ ${#expected} -eq 64 ] || fail "release $version has no $name.tar.gz"
    fetch "$name.tar.gz" "$work/archive"
    [ "$(sha256 "$work/archive")" = "$expected" ] ||
        fail "$name.tar.gz does not have its checksum; nothing was installed"
    tar -xzf "$work/archive" -C "$work" "$name/yebisu-bell" ||
        fail "cannot unpack $name.tar.gz"
    program=$work/$name/yebisu-bell
    if [ -L "$program" ] || [ ! -f "$program" ]; then
        fail "$name.tar.gz holds no program"
    fi

    # `mv` below would put the program into it.
    [ ! -d "$to/yebisu-bell" ] || fail "$to/yebisu-bell is a folder"
    if [ ! -L "$to/yebisu-bell" ] && [ -x "$to/yebisu-bell" ] && cmp -s "$program" "$to/yebisu-bell"; then
        say "yebisu-bell $version is already in $to"
        next_steps same
        return
    fi
    mkdir -p "$to"
    # Tried where it will be: a temporary folder may forbid programs. Renamed at
    # last, so a running yebisu-bell keeps its own file and nobody meets half of one.
    draft=$to/.yebisu-bell.$$
    cp "$program" "$draft"
    chmod 755 "$draft"
    said=$("$draft" --version) || fail "the program does not run on this host"
    [ "$said" = "yebisu-bell $version" ] || fail "the program is another version than $version"
    mv -f "$draft" "$to/yebisu-bell"
    draft=''
    say "yebisu-bell $version is in $to"
    next_steps new
}

main "$@"
