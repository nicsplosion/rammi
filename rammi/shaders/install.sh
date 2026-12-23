#!/bin/sh
# Installs rammi's kitty shaders into kitty's shaders folder
# (${XDG_CONFIG_HOME:-~/.config}/kitty/shaders, or $KITTY_CONFIG_DIRECTORY/shaders).
# Shaders (.slang) are always updated; pipeline files (.pipeline) hold your settings, so an
# existing one is kept unless you pass --force.
set -eu

force=0
case "${1:-}" in
    --force) force=1 ;;
    "") ;;
    *) echo "usage: $0 [--force]" >&2; exit 2 ;;
esac

here=$(cd "$(dirname "$0")" && pwd)
config=${KITTY_CONFIG_DIRECTORY:-${XDG_CONFIG_HOME:-$HOME/.config}/kitty}
dest=$config/shaders
mkdir -p "$dest"

for f in "$here"/rammi-*.slang; do
    cp "$f" "$dest/"
    echo "installed $dest/$(basename "$f")"
done
for f in "$here"/rammi-*.pipeline; do
    target=$dest/$(basename "$f")
    if [ -e "$target" ] && [ "$force" = 0 ]; then
        echo "kept      $target (yours; --force replaces it)"
    else
        cp "$f" "$target"
        echo "installed $target"
    fi
done

command -v slangc >/dev/null 2>&1 ||
    echo "note: kitty needs the slang compiler (slangc) for custom shaders; on Arch: pacman -S shader-slang"
echo
echo "Add to $config/kitty.conf, for example:"
echo "    custom_shaders rammi-chromatic-aberration rammi-rounded-corners"
