#!/usr/bin/env bash
# Builds a VIctory base other than this checkout and prints the path of its
# release victory.exe, for run.sh (VICTORY_BUILD) and scripts/proton-run.sh
# (VICTORY_EXE):
#
#   scripts/base.sh klbf-lab        # PastiiJay/klbf-lab: AMD cards
#   scripts/base.sh victory-fork    # fxceless/victory-fork: NVIDIA cards
#   scripts/base.sh victory-7900xtx # avatarmanz/VIctory-7900XTX: AMD cards
#   scripts/base.sh victory-corgi   # corgansm/victory-corgi: NVIDIA cards
#   scripts/base.sh belobug         # Belobug/VIctory-Belobug-AMD: AMD cards
#   scripts/base.sh victory-drae    # Draesia/victory-drae: victory-corgi and more
#   scripts/base.sh victory-neo     # KyleS98/VIctory-Neo: with AMD frame generation
#
# Each base is fetched at a fixed commit into ~/.cache/victory/bases,
# patched with scripts/bases/<name>/*.patch (fixes for Proton) and built
# with cargo-xwin. These bases compile their own HLSL with methods Wine's
# compiler lacks (RWByteAddressBuffer), so Microsoft's d3dcompiler_47.dll is
# put next to the exe: from D3DCOMPILER_47 when set, else
# ~/.local/share/victory/d3dcompiler_47.dll (copied from a Windows install's
# System32). VICTORY_BASE_SKIP leaves patches out (below).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
name="${1:?usage: scripts/base.sh klbf-lab|victory-fork|victory-7900xtx|victory-corgi|belobug|victory-drae|victory-neo}"
# Other repositories that hold the commit, tried after the base's own.
forks=()
case "$name" in
    klbf-lab) repo=https://github.com/PastiiJay/klbf-lab commit=3c2dbec66faafe6701d86090d5e7e53957f5c88c ;;
    victory-fork) repo=https://github.com/fxceless/victory-fork commit=085ee7c4c3d1dfaed41d683fa9f465a6f9dac8c3 ;;
    victory-7900xtx) repo=https://github.com/avatarmanz/VIctory-7900XTX commit=a9400a6d62ccc8309dab9a5f38a2eb730ce176aa ;;
    victory-corgi) repo=https://github.com/corgansm/victory-corgi commit=76eebd5de045053efc385cf477c174cf984cd749 ;;
    belobug) repo=https://github.com/Belobug/VIctory-Belobug-AMD commit=cd8dfc06ace7ccb91a19431e74bc2d0de2a10145 ;;
    # KyleS98/VIctory-Neo left GitHub on 2026-12-04: its forks hold the commit.
    victory-neo)
        repo=https://github.com/KyleS98/VIctory-Neo commit=041a95927095f85886df9b36ae58fe9cd393c7d6
        forks=(https://github.com/LordM8YT/VIctory-Nordic https://github.com/upipibi/VIctory-Neo)
        ;;
    victory-drae) repo=https://github.com/Draesia/victory-drae commit=10a5bbafca2446f4235657d3fcc8fa047286cf5d ;;
    *) echo "base.sh: unknown base $name (klbf-lab, victory-fork, victory-7900xtx, victory-corgi, belobug, victory-drae, victory-neo)" >&2; exit 2 ;;
esac

src="${XDG_CACHE_HOME:-$HOME/.cache}/victory/bases/$name-${commit:0:12}"
shopt -s nullglob
patches=("$ROOT/scripts/bases/$name"/*.patch)
# VICTORY_BASE_SKIP=26-translator-batch,22-nan-scrub: a build without those
# patches, in a folder of its own (<base>-skip-<names>), for a series that
# sets a patch against the build without it.
if [[ -n "${VICTORY_BASE_SKIP:-}" ]]; then
    IFS=, read -ra skip <<<"$VICTORY_BASE_SKIP"
    for n in "${skip[@]}"; do
        [[ -f "$ROOT/scripts/bases/$name/$n.patch" ]] ||
            { echo "base.sh: VICTORY_BASE_SKIP: no patch $n for $name" >&2; exit 2; }
    done
    kept=()
    for patch in "${patches[@]}"; do
        [[ " ${skip[*]} " == *" $(basename "$patch" .patch) "* ]] || kept+=("$patch")
    done
    patches=("${kept[@]}")
    src="$src-skip-$(IFS=+; echo "${skip[*]}")"
fi
# The patches applied, by content: a changed or new one is applied again
# over a clean checkout (the build directory stays).
want="$(cat /dev/null "${patches[@]}" | sha256sum | cut -d' ' -f1)"
if [[ "$(cat "$src/.prepared" 2>/dev/null)" != "$want" ]]; then
    if [[ ! -d "$src/.git" ]]; then
        echo "base.sh: fetching $name at ${commit:0:12}" >&2
        rm -rf "${src:?}"
        mkdir -p "$src"
        git -C "$src" init -q
        # GitHub first, then the base's forks, then git.gtahub.st's mirror
        # of it (forks get taken down: VIctory-7900XTX and
        # VIctory-Belobug-AMD on 2026-11-27).
        mirror="https://git.gtahub.st/github/$(basename "$(dirname "$repo")")--$(basename "$repo")"
        fetched=
        for url in "$repo" "${forks[@]}" "$mirror"; do
            if GIT_TERMINAL_PROMPT=0 git -C "$src" fetch -q --depth 1 "$url" "$commit"; then
                fetched=$url
                break
            fi
            echo "base.sh: ${commit:0:12} is not at $url" >&2
        done
        [[ -n "$fetched" ]] || { echo "base.sh: $name could not be fetched" >&2; exit 1; }
        git -C "$src" checkout -q FETCH_HEAD
    else
        echo "base.sh: applying $name's patches again" >&2
        git -C "$src" reset -q --hard
        git -C "$src" clean -fdq -e /target -e /.prepared
    fi
    for patch in "${patches[@]}"; do
        git -C "$src" apply "$patch"
    done
    echo "$want" >"$src/.prepared"
    rm -f "$src/target/x86_64-pc-windows-msvc/release/victory.exe"
fi

exe="$src/target/x86_64-pc-windows-msvc/release/victory.exe"
if [[ ! -f "$exe" ]]; then
    echo "base.sh: building $name (release), several minutes the first time" >&2
    (cd "$src" && XWIN_ACCEPT_LICENSE=1 CARGO_TARGET_DIR="$src/target" \
        cargo xwin build --release -p victory --target x86_64-pc-windows-msvc) >&2
fi

dll="${D3DCOMPILER_47:-${XDG_DATA_HOME:-$HOME/.local/share}/victory/d3dcompiler_47.dll}"
if [[ ! -f "$dll" ]]; then
    cat >&2 <<EOF
base.sh: $name needs Microsoft's d3dcompiler_47.dll, not found at $dll.
Copy it from a Windows install (C:\\Windows\\System32\\d3dcompiler_47.dll) to
that path, or set D3DCOMPILER_47 to a copy of it.
EOF
    exit 1
fi
# A 6.x one (Windows 8.1's, shipped by Firefox and winetricks, or Wine's own)
# knows no shader model 5.1: the indirect-argument clamp is not built and every
# indirect draw is dropped, a black world. Windows 10's (10.0.x) is needed.
# Without strings (binutils) the version is not read and the check is skipped.
if command -v strings >/dev/null; then
    version="$(strings -el "$dll" | grep -A1 -m1 '^FileVersion$' | tail -n1)"
    if [[ "$version" == 6.* && "${VICTORY_OLD_D3DCOMPILER:-0}" != 1 ]]; then
        cat >&2 <<EOF
base.sh: $dll is d3dcompiler_47 $version, which cannot compile cs_5_1: indirect
draws would be dropped and the world stay black. Copy Windows 10's or 11's
(FileVersion 10.0.x, from C:\\Windows\\System32\\d3dcompiler_47.dll) to that
path, or set D3DCOMPILER_47 to one. VICTORY_OLD_D3DCOMPILER=1 goes on anyway.
EOF
        exit 1
    fi
fi
# Copied beside the exe and renamed into place: a game still running from
# this folder keeps the file it loaded (cp -f would rewrite it under it).
if ! cmp -s "$dll" "$(dirname "$exe")/d3dcompiler_47.dll"; then
    cp "$dll" "$(dirname "$exe")/.d3dcompiler_47.dll.new"
    mv -f "$(dirname "$exe")/.d3dcompiler_47.dll.new" "$(dirname "$exe")/d3dcompiler_47.dll"
fi
echo "$exe"
