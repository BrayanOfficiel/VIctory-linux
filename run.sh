#!/usr/bin/env bash
# Runs a title with VIctory on Linux, under Proton (see docs/linux-proton.md).
#
#   ./run.sh <game folder, or the title's exe> [more `victory run` options]
#
# The VIctory build depends on the graphics card, unless VICTORY_BUILD names
# one: corgansm's victory-corgi on AMD and NVIDIA cards (built by
# scripts/base.sh), this
# checkout's build ("victory") on others. This checkout's release build is
# made first if it is missing (cargo-xwin). The title's watchdog is off
# unless VICTORY_NO_WATCHDOG says otherwise: a world load under Wine can
# outlast it.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"

usage() {
    echo "usage: ./run.sh <game folder, or the title's exe> [more victory run options]" >&2
    exit 2
}
[[ $# -ge 1 && "$1" != "-h" && "$1" != "--help" ]] || usage
game="$1"
shift

if [[ -d "$game" ]]; then
    mapfile -t exes < <(find "$game" -maxdepth 1 -type f -iname '*.exe' | sort)
    if [[ ${#exes[@]} -ne 1 ]]; then
        echo "run.sh: ${#exes[@]} .exe files in $game; name the title's exe instead" >&2
        exit 1
    fi
    title="${exes[0]}"
elif [[ -f "$game" ]]; then
    title="$game"
else
    echo "run.sh: no such folder or file: $game" >&2
    exit 1
fi

# The card's maker, from the kernel's view of the cards (an NVIDIA card wins
# over an AMD integrated GPU).
gpu_vendor() {
    local file vendors=""
    for file in /sys/class/drm/card*/device/vendor; do
        [[ -r "$file" ]] && vendors+=" $(<"$file")"
    done
    case "$vendors" in
        *0x10de*) echo nvidia ;;
        *0x1002*) echo amd ;;
        *) echo other ;;
    esac
}
build="${VICTORY_BUILD:-}"
if [[ -z "$build" ]]; then
    case "$(gpu_vendor)" in
        amd) build=victory-neo ;;
        nvidia) build=victory-neo ;;
        *) build=victory ;;
    esac
fi
echo "run.sh: VIctory build: $build (VICTORY_BUILD=victory, victory-7900xtx, victory-corgi, victory-drae, victory-neo, belobug, nvidia-alt, klbf-lab or victory-fork)" >&2

# A variable's value unless it is set already.
default() {
    [[ -n "${!1+x}" ]] || export "$1=$2"
}
case "$build" in
    victory)
        target="${CARGO_TARGET_DIR:-$ROOT/target}"
        exe="$target/x86_64-pc-windows-msvc/release/victory.exe"
        # Build every time: cargo does nothing when nothing changed, and a
        # stale exe here silently drops features (keybinds.conf first).
        echo "run.sh: building VIctory (release) if needed" >&2
        (cd "$ROOT" && XWIN_ACCEPT_LICENSE=1 cargo xwin build --release -p victory --target x86_64-pc-windows-msvc)
        ;;
    klbf-lab)
        exe="$("$ROOT/scripts/base.sh" klbf-lab)"
        # klbf-lab's settings for AMD cards (its docs/GUIDE.md), with late
        # waits off: they lose the device on RADV. It splits its own ballots
        # for 64-lane waves, so RADV's waves stay as they are.
        default VICTORY_SHADER_OPT 0
        default VICTORY_SKIP_PIPELINES 39f0e9aeb156a61c
        default VICTORY_LATE_WAIT 0
        default VICTORY_WIDE_BACK 0
        default VICTORY_PIPELINE_WAIT_MS 24
        default VICTORY_RELAY_COPY_QUEUE 0
        default VICTORY_CARD_BUFFERS_MIN_MB 1
        default VICTORY_CARD_BUFFERS_MB 1024
        default VICTORY_RADV_WAVE32 0
        ;;
    victory-7900xtx | nvidia-alt | belobug)
        # Belobug/VIctory-Belobug-AMD: VIctory-7900XTX's newer renderer
        # with RX 9070 XT fixes and textures sent ahead of each submission.
        exe="$("$ROOT/scripts/base.sh" "${build/nvidia-alt/victory-7900xtx}")"
        # Its own settings (scripts/play.ps1 there, without -Safe).
        for setting in TEXTURE_NO_WAIT=1 RELAY=2 WIDE_BACK=1 CARD_REHASH_RUNS=1 JOIN_COPIES=1 \
            INDIRECT_WINDOW=1 RELAY_COPY=1 CARD_STEPS=2 INDIRECT_BATCH=2 MAP_THREADS=1 \
            TITLE_PRIORITIES=0 CARD_AWAKE=1 SHOW_AFTER=1 AMBIENT=0.8 D3D12_DRED=light \
            THIN=1 JOIN_PARTS=8 UPLOAD_AHEAD=1; do
            default "VICTORY_${setting%%=*}" "${setting#*=}"
        done
        if [[ "$build" == nvidia-alt ]]; then
            # The same build on NVIDIA cards, with trustno1-coder's
            # VIctory-NVIDIA settings: more dynamic slots on a view heap
            # capped at 1,000,000 views (patch 06), and card buffers.
            for setting in DYNAMIC_SLOTS=524288 CARD_BUFFERS_MIN_MB=1 CARD_BUFFERS_MB=1536; do
                default "VICTORY_${setting%%=*}" "${setting#*=}"
            done
        fi
        ;;
    victory-corgi | victory-drae)
        # victory-drae: Draesia's victory-corgi with 4 KiB parts fetched
        # back (VICTORY_FETCH_PARTS), one pipeline-wait budget for all
        # threads, a larger buffer-lookup cache and Switch Pro pads.
        exe="$("$ROOT/scripts/base.sh" "$build")"
        # Its own settings, by card: scripts/play-nvidia.ps1 there on NVIDIA
        # cards (measured on an RTX 5070: 20-22 fps, no device loss), its
        # play-highram.ps1 elsewhere (every title buffer copied to the card,
        # results fetched in flight checked: more card and host memory).
        # VICTORY_PROFILE=nvidia or highram picks one.
        profile="${VICTORY_PROFILE:-$([[ "$(gpu_vendor)" == nvidia ]] && echo nvidia || echo highram)}"
        common="TEXTURE_NO_WAIT=0 RELAY=2 WIDE_BACK=1 CARD_REHASH_RUNS=1 JOIN_COPIES=1
            INDIRECT_WINDOW=1 RELAY_COPY=1 CARD_STEPS=2 INDIRECT_BATCH=2 MAP_THREADS=1
            TITLE_PRIORITIES=0 CARD_AWAKE=1 SHOW_AFTER=1 AMBIENT=0.8 D3D12_DRED=light
            SKIP_PIPELINES=none JOIN_PARTS=8 UPLOAD_AHEAD=1 PIPELINE_WAIT_MS=10000
            DYNAMIC_SLOTS=524288 OWN_UPSCALER=1 BVH_MISS=1 CARD_BUFFERS_MIN_MB=1
            CARD_BUFFERS_MB=1536 COMPOSE=1 WC_NO_BACK=1 AMBIENT_ALPHA=4 REFLECT_MOST=0.5
            SKIN_FILL=1 SKIN_LAYERS=off"
        case "$profile" in
            nvidia) own="THIN=1 RENDER_SCALE=0.5" ;;
            highram) own="THIN=0 F16_NEAREST=1 CARD_ALL=1 FETCH_CHECK=1
                PAIRED_ONLY=b5b838548eaa4050638308fb2c805641,2431bbe7dc154ad759d20bc954829c1c" ;;
            *) echo "run.sh: unknown VICTORY_PROFILE $profile (nvidia or highram)" >&2; exit 2 ;;
        esac
        echo "run.sh: victory-corgi settings: $profile" >&2
        for setting in $common $own; do
            default "VICTORY_${setting%%=*}" "${setting#*=}"
        done
        # victory-corgi's menu of live settings (render scale, ambient light,
        # card memory, ray tracing...), over the game's top right corner,
        # shown and hidden with F8. The render scale chosen there holds from
        # the next start (the file outlives the run); VICTORY_LIVE_FILE= off.
        if [[ "$build" == victory-corgi ]]; then
            default VICTORY_LIVE_FILE "${XDG_DATA_HOME:-$HOME/.local/share}/victory/live-settings.txt"
            # The scale set in the F8 menu outlives the run and goes before
            # the profile's: at 0.75 the title ran out of its own memory as
            # it started (int3 at +0x2219650, three runs out of three).
            if [[ -f "$VICTORY_LIVE_FILE" ]]; then
                scale="$(sed -n 's/^VICTORY_RENDER_SCALE=//p' "$VICTORY_LIVE_FILE" | tail -1)"
                if [[ -n "$scale" ]] && awk -v s="$scale" 'BEGIN { exit !(s > 0.7) }'; then
                    if [[ "$profile" == nvidia ]]; then
                        cp "$VICTORY_LIVE_FILE" "$VICTORY_LIVE_FILE.old"
                        sed -i 's/^VICTORY_RENDER_SCALE=.*/VICTORY_RENDER_SCALE=0.5/' "$VICTORY_LIVE_FILE"
                        echo "run.sh: the F8 menu had left a render scale of $scale: above 0.7 the game stops as it starts, so it is 0.5 now (the file as it was: $VICTORY_LIVE_FILE.old)" >&2
                    else
                        echo "run.sh: the F8 menu left a render scale of $scale in $VICTORY_LIVE_FILE: above 0.7 the game may stop as it starts. To go back: mv '$VICTORY_LIVE_FILE' '$VICTORY_LIVE_FILE.old'" >&2
                    fi
                fi
            fi
        fi
        ;;
    victory-fork)
        exe="$("$ROOT/scripts/base.sh" victory-fork)"
        ;;
    victory-neo)
        # KyleS98's VIctory-Neo: started with its own `play` command (below).
        exe="$("$ROOT/scripts/base.sh" victory-neo)"
        ;;
    *)
        echo "run.sh: unknown VICTORY_BUILD $build" >&2
        exit 2
        ;;
esac
if [[ "$build" != victory ]]; then
    # Its own HLSL needs Microsoft's compiler, put next to the exe.
    export WINEDLLOVERRIDES="d3dcompiler_47=n,b;${WINEDLLOVERRIDES:-}"
fi
export VICTORY_NO_WATCHDOG="${VICTORY_NO_WATCHDOG-1}"
# 60 frames a second instead of the title's 30, unless VICTORY_FRAME_RATE
# says otherwise (0: no pacing). This checkout reads VICTORY_FRAME_RATE;
# VIctory-7900XTX takes an interval and gives the title the same rate, so
# its game time follows.
export VICTORY_FRAME_RATE="${VICTORY_FRAME_RATE-60}"
if [[ "$build" == victory-7900xtx || "$build" == nvidia-alt || "$build" == victory-corgi || "$build" == victory-drae || "$build" == belobug ]]; then
    if [[ "$VICTORY_FRAME_RATE" == 0 ]]; then
        default VICTORY_FRAME_INTERVAL_MS 0
    else
        default VICTORY_FRAME_INTERVAL_MS "$(awk -v r="$VICTORY_FRAME_RATE" 'BEGIN { printf "%.3f", 1000 / r }')"
    fi
fi
# The title's BVH walks need vkd3d-proton master's dxil-spirv (Proton's
# recurses without end on them, which stops pipelines being made).
if [[ -z "${VICTORY_VKD3D_DIR+x}" ]] && ! "$ROOT/scripts/vkd3d-proton-master.sh" >/dev/null; then
    echo "run.sh: vkd3d-proton master is missing (no network?): pipelines may stop being made" >&2
fi

# On RADV, vkd3d-proton master reads descriptors through
# VK_EXT_descriptor_heap; the title's face network then gives expressions
# two to three times too strong, some clothes come out black and trees
# flicker. Through VK_EXT_descriptor_buffer, the way it takes on AMDVLK,
# they are right (RX 6950 XT, Mesa 26.2.6). VICTORY_DESCRIPTOR_HEAP=1 keeps
# the heap.
if [[ "$(gpu_vendor)" == amd && "${VICTORY_DRIVER:-}" != amdvlk && "${VICTORY_DESCRIPTOR_HEAP:-0}" != 1 ]]; then
    case ",${VKD3D_CONFIG:-}," in
        *,no_descriptor_heap,*) ;;
        *) export VKD3D_CONFIG="${VKD3D_CONFIG:+$VKD3D_CONFIG,}no_descriptor_heap" ;;
    esac
fi

# VICTORY_DRIVER=amdvlk: AMD's own Vulkan driver instead of RADV
# (scripts/amdvlk.sh), the one the title's face animation is right on.
if [[ "${VICTORY_DRIVER:-}" == amdvlk ]]; then
    if icd="$("$ROOT/scripts/amdvlk.sh")"; then
        export VK_DRIVER_FILES="$icd"
        echo "run.sh: Vulkan driver: AMDVLK" >&2
    else
        echo "run.sh: AMDVLK could not be fetched: staying on the system's driver" >&2
    fi
fi

# Series S mode unless --console is given, for the builds that hand the
# title's upscaling to AMD FidelityFX on the host: the title renders at
# 1280x720 and upscales with the PC build of AMD's SDK (the console's draws
# white under Proton). In the prologue's cell a frame took 220 to 270 ms
# instead of 290 to 380 in Series X mode (this checkout, RX 6950 XT).
console=()
if [[ "$build" == victory || "$build" == klbf-lab || "$build" == victory-corgi || "$build" == victory-drae || "$build" == belobug || "$build" == victory-neo ]]; then
    ffx="${XDG_DATA_HOME:-$HOME/.local/share}/victory/fidelityfx"
    sdk="https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/raw/v2.4.0/Kits/FidelityFX/signedbin"
    # The SDK 2.4.0 files' SHA-256: a download is kept only if it matches.
    declare -A sums=(
        [amd_fidelityfx_loader_dx12.dll]=e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb
        [amd_fidelityfx_upscaler_dx12.dll]=aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace
    )
    if [[ "$build" == victory-neo ]]; then
        # AMD's frame generation (FSR 3), for a Radeon alone: no DLSS needed.
        sums[amd_fidelityfx_framegeneration_dx12.dll]=e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6
    fi
    matches() {
        echo "${sums[$1]}  $2" | sha256sum --quiet -c - >/dev/null 2>&1
    }
    ffx_ok=1
    for dll in "${!sums[@]}"; do
        if [[ ! -s "$ffx/$dll" ]]; then
            mkdir -p "$ffx"
            echo "run.sh: downloading $dll (AMD FidelityFX SDK 2.4.0, MIT licence)" >&2
            if curl -fL --retry 3 -o "$ffx/$dll.part" "$sdk/$dll" && matches "$dll" "$ffx/$dll.part"; then
                mv "$ffx/$dll.part" "$ffx/$dll"
            else
                rm -f "${ffx:?}/$dll.part"
            fi
        fi
        if ! matches "$dll" "$ffx/$dll"; then
            echo "run.sh: $ffx/$dll is missing or not the SDK 2.4.0 file: Series X mode" >&2
            ffx_ok=0
        fi
    done
    if (( ffx_ok )); then
        # This checkout reads the first name, klbf-lab the second.
        default VICTORY_FIDELITYFX_DIR "Z:${ffx//\//\\}"
        default VICTORY_FFX_DIR "$VICTORY_FIDELITYFX_DIR"
        if [[ " $* " != *" --console "* ]]; then
            console=(--console series-s)
        fi
    fi
fi
# VICTORY_DIAG=1: the same build's diagnostics exe, when it was built
# (cargo xwin build --profile diag --features diagnostics in its folder).
if [[ "${VICTORY_DIAG:-0}" == 1 ]]; then
    diag="${exe/\/release\//\/diag\/}"
    if [[ -f "$diag" ]]; then exe="$diag"; else echo "run.sh: no diagnostics build at $diag" >&2; fi
fi
# The stand-in pad's keys: a `keybinds.conf` in this folder (copy
# `keybinds.example.conf`) is passed to the game when VICTORY_KEYBINDS
# says nothing. Edit it while the title runs; changes land within a second.
if [[ -z "${VICTORY_KEYBINDS:-}" && -f "$ROOT/keybinds.conf" ]]; then
    export VICTORY_KEYBINDS="$ROOT/keybinds.conf"
fi
if [[ "$build" == victory-neo ]]; then
    # Its `play` takes its settings as options and `--set NAME=value`: the
    # VICTORY_* in the environment are cleared, but for paths. Ours first;
    # an option given on the command line takes its place.
    has() { [[ " ${*:2} " == *" $1 "* ]]; }
    options=()
    has --series-s "$@" || has --series-x "$@" || options+=(--series-s)
    # `play` wipes the VICTORY_* of the environment (our file's name is not on
    # its kept list), so the keybinds file goes in as a `--set`: the game reads
    # it as a Windows path, hence the Z: on a host one.
    if [[ -n "${VICTORY_KEYBINDS:-}" && " $* " != *"VICTORY_KEYBINDS"* ]]; then
        case "$VICTORY_KEYBINDS" in
            /*) kb="Z:$VICTORY_KEYBINDS" ;;
            *) kb="$VICTORY_KEYBINDS" ;;
        esac
        options+=(--set "VICTORY_KEYBINDS=$kb")
    fi
    if ! has --dlss "$@" && ! has --fsr "$@"; then
        options+=(--fsr quality)
        # VICTORY_FRAMEGEN: frames shown per drawn one, made by AMD FSR 3 (2; 0: none).
        has --framegen "$@" || [[ "${VICTORY_FRAMEGEN:-2}" == 0 ]] || options+=(--framegen "${VICTORY_FRAMEGEN:-2}")
    fi
    has --fps "$@" || options+=(--fps 60)
    # NVIDIA's DLSS files: Neo fetches them with PowerShell (`victory
    # get-dlss`), which Proton lacks. The same Streamline release
    # (scripts/get-nvidia-sdks.ps1 in Neo) goes into the folder Neo looks in;
    # Neo checks NVIDIA's signatures on them. With --dlss or VICTORY_GET_DLSS=1.
    if has --dlss "$@" || [[ "${VICTORY_GET_DLSS:-0}" == 1 ]]; then
        prefix="${PREFIX:-${XDG_DATA_HOME:-$HOME/.local/share}/victory/proton}"
        sl="$prefix/pfx/drive_c/users/steamuser/AppData/Local/victory/nvidia-sdk/Streamline"
        if [[ ! -f "$sl/bin/x64/sl.interposer.dll" ]]; then
            tag=v2.14.16
            echo "run.sh: fetching NVIDIA Streamline $tag (DLSS, NVIDIA's licences) into $sl" >&2
            tmp="$(mktemp -d)"
            if curl -fL --retry 3 --progress-bar -o "$tmp/sl.zip" \
                "https://github.com/NVIDIA-RTX/Streamline/releases/download/$tag/streamline-sdk-$tag.zip"; then
                mkdir -p "$sl/bin/x64"
                python3 -I - "$tmp/sl.zip" "$sl" <<'PY'
import os, sys, zipfile
want = {"sl.interposer.dll", "sl.common.dll", "sl.dlss.dll", "sl.dlss_g.dll",
        "sl.reflex.dll", "sl.pcl.dll", "nvngx_dlss.dll", "nvngx_dlssg.dll"}
with zipfile.ZipFile(sys.argv[1]) as z:
    for n in z.namelist():
        base = os.path.basename(n)
        if "development" in n:
            continue
        if base in want and n.endswith("bin/x64/" + base):
            to = os.path.join(sys.argv[2], "bin", "x64", base)
        elif n.count("/") <= 1 and base == "license.txt":
            to = os.path.join(sys.argv[2], base)
        else:
            continue
        with z.open(n) as src, open(to, "wb") as dst:
            dst.write(src.read())
PY
            fi
            rm -rf "$tmp"
            [[ -f "$sl/bin/x64/sl.interposer.dll" ]] ||
                echo "run.sh: Streamline did not arrive: Neo runs without DLSS" >&2
        fi
    fi
    # Neo starts itself again through PowerShell (after the warm-up start of
    # a new victory.exe with DLSS frame generation, and from the F1 menu,
    # PRELOAD SHADERS among others), which Proton lacks: the game logs
    # "settings menu: restarting" and ends. It is started again here, with
    # VICTORY_PRELOAD=1 when it asked for the preload (read by Neo before
    # `play` clears the VICTORY_* variables).
    out="$(mktemp -t victory-neo.XXXXXX)"
    trap 'rm -f "$out"' EXIT
    while :; do
        set +e
        # The log goes on to the terminal and only its restart lines are kept
        # (it is in colour: its codes sit between "preload" and "=true").
        {
            VICTORY_EXE="$exe" "$ROOT/scripts/proton-run.sh" play "Z:$(realpath "$title")" "${options[@]}" "$@" 2>&1 |
                tee >(cat >&3) | sed 's/\x1b\[[0-9;]*m//g' | grep -a 'settings menu: restarting' >"$out"
            code=${PIPESTATUS[0]}
        } 3>&1
        set -e
        restart="$(tail -n 1 "$out")"
        [[ -n "$restart" ]] || exit "$code"
        if [[ "$restart" == *"preload=true"* ]]; then export VICTORY_PRELOAD=1; else unset VICTORY_PRELOAD; fi
        echo "run.sh: VIctory-Neo asked to start again (its PowerShell restart does nothing under Proton): starting it again" >&2
        sleep 3
    done
fi
VICTORY_EXE="$exe" exec "$ROOT/scripts/proton-run.sh" run "$title" --execute "${console[@]}" "$@"
