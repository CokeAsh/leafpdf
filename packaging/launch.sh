#!/bin/sh
set -eu
root=$(dirname "$(readlink -f "$0")")
case "${0##*/}" in
  leafpdf) tool=leafpdf ;;
  pdftotext|chafa) tool=${0##*/} ;;
  *) echo "Unknown bundled tool" >&2; exit 1 ;;
esac
# Only use the private loader for the bundled programs. In particular, do
# not export LD_LIBRARY_PATH to the user's SSH client or ProxyCommand.
if [ "$tool" = leafpdf ]; then
    PATH="$root/tools:$PATH"
    export PATH
fi
export FONTCONFIG_FILE="$root/fonts.conf"
export GIO_MODULE_DIR="$root/empty"
export GSETTINGS_BACKEND=memory
# The packaged Poppler locates CMaps relative to this directory descriptor.
exec 9<"$root/share/poppler"
exec "$root/lib/ld-linux-x86-64.so.2" --inhibit-cache --library-path "$root/lib" "$root/bin/$tool" "$@"
