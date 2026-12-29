#!/bin/sh
# Installs Crux Buddies for the current user. No root needed.
#
#   curl -fsSL https://raw.githubusercontent.com/Maxogravo/crux-buddies/main/install.sh | sh
#
# Settings (environment variables):
#   CRUX_VERSION   a release tag such as v0.1.0   (default: the latest)
#   CRUX_BIN_DIR   where the game goes            (default: ~/.local/bin)
set -eu

REPO="Maxogravo/crux-buddies"

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "this script needs '$1'"; }

# Everything is in a function, so a download cut off halfway runs nothing.
main() {
    need curl
    need tar
    need sha256sum

    [ "$(uname -s)" = Linux ] || die "there are only Linux downloads so far. See https://github.com/$REPO to build it yourself."
    case "$(uname -m)" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) die "no download for $(uname -m). See https://github.com/$REPO to build it yourself." ;;
    esac

    version="${CRUX_VERSION:-latest}"
    if [ "$version" = latest ]; then
        url="https://github.com/$REPO/releases/latest/download"
    else
        url="https://github.com/$REPO/releases/download/$version"
    fi
    url="${CRUX_BASE_URL:-$url}" # for testing
    bin_dir="${CRUX_BIN_DIR:-$HOME/.local/bin}"
    file="crux-buddies-$arch-linux.tar.gz"

    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' INT TERM

    say "Downloading Crux Buddies ($version, $arch)..."
    curl -fsSL "$url/$file" -o "$tmp/$file" || die "could not download $url/$file"
    curl -fsSL "$url/$file.sha256" -o "$tmp/$file.sha256" || die "could not download the checksum"
    (cd "$tmp" && sha256sum -c "$file.sha256" >/dev/null 2>&1) || die "the download is damaged; please try again"
    tar -xzf "$tmp/$file" -C "$tmp"

    mkdir -p "$bin_dir"
    # Copy beside it, then swap, so updating works even while the game is running.
    cp "$tmp/crux-buddies/crux-buddies" "$bin_dir/.crux-buddies.new"
    chmod 755 "$bin_dir/.crux-buddies.new"
    mv -f "$bin_dir/.crux-buddies.new" "$bin_dir/crux-buddies"
    say "Installed to $bin_dir/crux-buddies"

    if command -v ldd >/dev/null 2>&1; then
        missing="$(ldd "$bin_dir/crux-buddies" 2>&1 | grep 'not found' || true)"
        if [ -n "$missing" ]; then
            say "" "Some system libraries are missing or too old:" "$missing"
            say "On Debian or Ubuntu, try: sudo apt install libasound2 libudev1   (libasound2t64 on newer versions)"
        fi
    fi

    case ":$PATH:" in
        *":$bin_dir:"*) say "Play with: crux-buddies" ;;
        *)
            say "Play with: $bin_dir/crux-buddies"
            say "To type just 'crux-buddies', add $bin_dir to your PATH."
            ;;
    esac
}

main "$@"
