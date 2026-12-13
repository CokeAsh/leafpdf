#!/bin/sh
# LeafPDF portable for Linux x86_64. The gzip archive follows the script.
set -eu
digest=@SHA256@
base=${XDG_CACHE_HOME:-${HOME:?Set HOME or XDG_CACHE_HOME}/.cache}/leafpdf
dest="$base/$digest"
if [ ! -f "$dest/.complete" ]; then
    (
        umask 077
        mkdir -p "$base"
        tmp=$(mktemp -d "$base/.install-XXXXXXXX")
        trap 'rm -rf -- "$tmp"' EXIT
        trap 'exit 1' HUP INT TERM
        tail -n +@LINE@ "$0" > "$tmp/archive"
        actual=$(sha256sum < "$tmp/archive")
        if [ "${actual%% *}" != "$digest" ]; then
            echo "LeafPDF download is incomplete or corrupt. Copy the portable file again." >&2
            exit 1
        fi
        mkdir "$tmp/app"
        tar -xzf "$tmp/archive" -C "$tmp/app" --strip-components=1
        touch "$tmp/app/.complete"
        mv -T "$tmp/app" "$dest" 2>/dev/null || test -f "$dest/.complete"
    )
fi
exec "$dest/leafpdf" "$@"
exit 1
