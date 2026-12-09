#!/usr/bin/env bash
# Runs scripts/install-larp.sh against stand-in archives in a throwaway home.
#
#   scripts/tests/install-larp.test.sh
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
installer="$ROOT/scripts/install-larp.sh"
work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT
failures=0

check() { # check <what> <command...>
    if "${@:2}" >/dev/null 2>&1; then
        echo "ok   $1"
    else
        echo "FAIL $1"
        failures=$((failures + 1))
    fi
}

# The full archive holds a Larp folder, the patch archive that folder's files.
mkdir -p "$work/full/Larp/bin/shader-replace" "$work/full/Larp/linux" "$work/patch/bin" "$work/patch/linux"
echo official >"$work/full/Larp/bin/larp.exe"
echo kept >"$work/full/Larp/bin/shader-replace/one.dxil"
printf '#!/usr/bin/env bash\ntouch "$HOME/setup-ran"\n' >"$work/full/Larp/linux/setup.sh"
echo official >"$work/full/Larp/linux/run.sh"
chmod +x "$work/full/Larp/linux/"*.sh
echo patched >"$work/patch/bin/larp.exe"
echo patched >"$work/patch/linux/run.sh"
chmod +x "$work/patch/linux/run.sh"
(cd "$work/full" && zip -q -r "$work/full.zip" Larp)
(cd "$work/patch" && zip -q -r "$work/patch.zip" .)

install() { # install <home> <args...>
    local home="$1"
    shift
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u XDG_DESKTOP_DIR -u XDG_CURRENT_DESKTOP \
        HOME="$home" \
        LARP_FULL_URL="file://$work/full.zip" \
        LARP_FULL_SHA256="${FULL_SHA256:-$(sha256sum "$work/full.zip" | cut -d' ' -f1)}" \
        LARP_PATCH_URL="file://$work/patch.zip" \
        LARP_PATCH_SHA256="$(sha256sum "$work/patch.zip" | cut -d' ' -f1)" \
        bash "$installer" "$@"
}

home="$work/home1"
mkdir -p "$home/Desktop"
install "$home" --dir "$home/Games" --game "$home/title/game.exe" >"$work/out1" 2>&1
check "the install succeeds" test $? -eq 0
check "the patch archive's program replaces the official one" grep -qx patched "$home/Games/Larp/bin/larp.exe"
check "the official files the patch archive lacks are kept" grep -qx kept "$home/Games/Larp/bin/shader-replace/one.dxil"
check "larp's setup.sh has run" test -f "$home/setup-ran"
entry="$home/.local/share/applications/larp.desktop"
check "the menu entry starts the installed run.sh" grep -qxF "Exec=\"$home/Games/Larp/linux/run.sh\" --no-tail" "$entry"
check "the desktop folder has the launcher, executable" test -x "$home/Desktop/larp.desktop"
saved() { (source "$1" && [[ "$LARP_GAME_EXE" == "$2" ]]); } # saved <linux.env> <path>
check "the title's path is saved for run.sh" saved "$home/.config/larp/linux.env" "$home/title/game.exe"

# A second install keeps what the user already has.
echo mine >"$entry"
echo 'LARP_GAME_EXE="/somewhere/else.exe"' >"$home/.config/larp/linux.env"
install "$home" --dir "$home/Games" --game "$home/title/game.exe" >"$work/out2" 2>&1
check "an existing menu entry is left alone" grep -qx mine "$entry"
check "a saved title path is left alone" saved "$home/.config/larp/linux.env" /somewhere/else.exe

# A corrupted download installs nothing.
home="$work/home2"
mkdir -p "$home"
FULL_SHA256=0000000000000000000000000000000000000000000000000000000000000000 \
    install "$home" --dir "$home/Games" >"$work/out3" 2>&1
check "a wrong checksum fails" test $? -ne 0
check "a wrong checksum extracts nothing" test ! -e "$home/Games/Larp"

# --no-shortcut and --no-setup leave both out.
home="$work/home3"
mkdir -p "$home/Desktop"
install "$home" --dir "$home/Games" --no-shortcut --no-setup >"$work/out4" 2>&1
check "--no-shortcut writes no menu entry" test ! -e "$home/.local/share/applications/larp.desktop"
check "--no-shortcut writes no desktop launcher" test ! -e "$home/Desktop/larp.desktop"
check "--no-setup does not run setup.sh" test ! -e "$home/setup-ran"

if ((failures)); then
    echo "$failures failed"
    for f in "$work"/out*; do echo "--- $f"; tail -n 5 "$f"; done
    exit 1
fi
echo "all passed"
