#!/usr/bin/env bash
# Installs the larp build this repository publishes (docs/larp.md), ready to
# run:
#
#   scripts/install-larp.sh [options]
#   curl -fsSL https://raw.githubusercontent.com/BrayanOfficiel/VIctory-linux/main/scripts/install-larp.sh | bash
#
# It downloads larp's own Linux package and this repository's archive of the
# files it changes, checks both against their SHA-256, extracts the second
# over the first, runs larp's linux/setup.sh and adds a launcher to the
# applications menu and to the desktop folder. Nothing a user already has is
# replaced: an existing launcher and a saved title path are left alone.
set -euo pipefail

FULL_URL="${LARP_FULL_URL:-https://github.com/larpcity/larp/releases/download/v1.3.1-linux-rc.4/larp-v1.3.1-linux-rc.4-linux-FULL.zip}"
FULL_SHA256="${LARP_FULL_SHA256:-563c92d63fa9481085730c0edcd50ebd93394a82161132ee13f04791655cb1ef}"
PATCH_URL="${LARP_PATCH_URL:-https://github.com/BrayanOfficiel/VIctory-linux/releases/download/larp-v1.3.1-linux-rc.4-1/larp-v1.3.1-linux-rc.4-victory-linux-1.zip}"
PATCH_SHA256="${LARP_PATCH_SHA256:-e244e5c242613fbbeae3e08bd1bddfa28d307233c8fed34d12df314daf7c7dc9}"

usage() {
    cat <<'USAGE'
Usage: install-larp.sh [options]

  --dir <folder>    Where the Larp folder goes (default: ~/Games)
  --game <path>     The title's executable or its folder, saved for run.sh
                    in ~/.config/larp/linux.env unless one is saved already
  --name <name>     The launcher's name (default: larp)
  --icon <file>     A picture for the launcher (default: the theme's games icon)
  --no-shortcut     Add no launcher
  --no-setup        Do not run larp's linux/setup.sh
  -h, --help        Show this help
USAGE
}

dir="$HOME/Games"
game=
name=larp
icon=applications-games
shortcut=1
setup=1
while (($#)); do
    case "$1" in
        --dir | --game | --name | --icon)
            (($# >= 2)) || { echo "install-larp.sh: $1 needs a value" >&2; exit 2; }
            case "$1" in
                --dir) dir="$2" ;;
                --game) game="$2" ;;
                --name) name="$2" ;;
                --icon) icon="$(realpath "$2")" ;;
            esac
            shift 2
            ;;
        --no-shortcut) shortcut=0; shift ;;
        --no-setup) setup=0; shift ;;
        -h | --help) usage; exit 0 ;;
        *) echo "install-larp.sh: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

for tool in curl unzip sha256sum; do
    command -v "$tool" >/dev/null || { echo "install-larp.sh: $tool is needed and was not found" >&2; exit 1; }
done

downloads="$(mktemp -d)"
trap 'rm -rf "${downloads:?}"' EXIT

fetch() { # fetch <url> <sha256> <file>
    echo "Downloading $(basename "$1")"
    curl -fL --retry 3 --progress-bar -o "$3" "$1"
    echo "$2  $3" | sha256sum -c --quiet - ||
        { echo "install-larp.sh: $(basename "$1") does not match its SHA-256, nothing was installed" >&2; exit 1; }
}

# Both archives are checked before either is extracted.
fetch "$FULL_URL" "$FULL_SHA256" "$downloads/full.zip"
fetch "$PATCH_URL" "$PATCH_SHA256" "$downloads/patch.zip"
mkdir -p "$dir"
dir="$(cd "$dir" && pwd)"
larp="$dir/Larp"
unzip -q -o "$downloads/full.zip" -d "$dir"
unzip -q -o "$downloads/patch.zip" -d "$larp"
echo "Installed in $larp"

config="${XDG_CONFIG_HOME:-$HOME/.config}/larp/linux.env"
if [[ -n "$game" ]]; then
    if grep -qs '^[[:space:]]*\(export[[:space:]]\+\)\?LARP_GAME_EXE=' "$config"; then
        echo "The title's path saved in $config is kept"
    else
        mkdir -p "$(dirname "$config")"
        printf 'LARP_GAME_EXE=%q\n' "$(realpath -m "$game")" >>"$config"
        echo "The title's path is saved in $config"
    fi
fi

# One launcher for every desktop: the applications menu reads it from the
# data folder, and a copy goes to the desktop folder where there is one.
write_launcher() { # write_launcher <file>
    if [[ -e "$1" ]]; then
        echo "$1 exists and is kept"
        return 1
    fi
    mkdir -p "$(dirname "$1")"
    cat >"$1" <<LAUNCHER
[Desktop Entry]
Type=Application
Name=$name
Comment=larp under Proton
Exec="$larp/linux/run.sh" --no-tail
Icon=$icon
Terminal=false
Categories=Game;
LAUNCHER
    echo "Launcher written: $1"
}

# A launcher on the desktop is run only once marked as trusted: by its
# executable bit (KDE Plasma, LXQt), by gio's flag (GNOME, Cinnamon, MATE)
# or by its checksum (Xfce).
trust() { # trust <file>
    chmod +x "$1"
    command -v gio >/dev/null || return 0
    gio set "$1" metadata::trusted true 2>/dev/null || true
    if [[ "${XDG_CURRENT_DESKTOP:-}" == *XFCE* ]]; then
        gio set -t string "$1" metadata::xfce-exe-checksum "$(sha256sum "$1" | cut -d' ' -f1)" 2>/dev/null || true
    fi
}

if ((shortcut)); then
    menu="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    if write_launcher "$menu/larp.desktop"; then
        command -v update-desktop-database >/dev/null && update-desktop-database -q "$menu" 2>/dev/null || true
    fi
    desktop="$(command -v xdg-user-dir >/dev/null && xdg-user-dir DESKTOP || echo "$HOME/Desktop")"
    if [[ -d "$desktop" && "$desktop" != "$HOME" ]] && write_launcher "$desktop/larp.desktop"; then
        trust "$desktop/larp.desktop"
    fi
fi

if ((setup)); then
    echo "Running larp's linux/setup.sh"
    bash "$larp/linux/setup.sh" ||
        echo "install-larp.sh: linux/setup.sh failed. Run it again from $larp once what it asks for is there" >&2
fi

if [[ -z "$game" ]] && ! grep -qs 'LARP_GAME_EXE=' "$config"; then
    echo "To start from the launcher, save the title's path: echo 'LARP_GAME_EXE=/path/to/the/title.exe' >> $config"
fi
echo "Start with: $larp/linux/run.sh"
