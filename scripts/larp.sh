#!/usr/bin/env bash
# Prepares the source of the larp build this repository publishes and prints
# its path (docs/larp.md):
#
#   scripts/larp.sh
#
# larpcity/larp, itself a modified VIctory, is fetched at a fixed commit into
# ~/.cache/victory/bases and patched with scripts/bases/larp/*.patch. The
# keybinds editor's controller picture is this checkout's own
# (apps/keybinds-editor/assets), too large for a patch here. The tree then
# builds with its own linux/build.sh.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
repo=https://github.com/larpcity/larp
commit=e6e2350ba34e094f3c546530d7d6636e2f81a9f0
picture="$ROOT/apps/keybinds-editor/assets/controller.png"

src="${XDG_CACHE_HOME:-$HOME/.cache}/victory/bases/larp-${commit:0:12}"
shopt -s nullglob
patches=("$ROOT/scripts/bases/larp"/*.patch)
# What is applied, by content: a changed or new patch is applied again over a
# clean checkout (the build directory stays).
want="$(cat "${patches[@]}" "$picture" | sha256sum | cut -d' ' -f1)"
if [[ "$(cat "$src/.prepared" 2>/dev/null)" != "$want" ]]; then
    if [[ ! -d "$src/.git" ]]; then
        echo "larp.sh: fetching larp at ${commit:0:12}" >&2
        rm -rf "${src:?}"
        mkdir -p "$src"
        git -C "$src" init -q
        GIT_TERMINAL_PROMPT=0 git -C "$src" fetch -q --depth 1 "$repo" "$commit" ||
            { echo "larp.sh: ${commit:0:12} could not be fetched from $repo" >&2; exit 1; }
        git -C "$src" checkout -q FETCH_HEAD
    else
        echo "larp.sh: applying the patches again" >&2
        git -C "$src" reset -q --hard
        git -C "$src" clean -fdq -e /target -e /.prepared
    fi
    for patch in "${patches[@]}"; do
        git -C "$src" apply --whitespace=nowarn "$patch"
    done
    cp "$picture" "$src/apps/keybinds-editor/assets/controller.png"
    echo "$want" >"$src/.prepared"
fi
echo "$src"
