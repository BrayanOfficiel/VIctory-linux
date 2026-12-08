#!/usr/bin/env bash
# scripts/collect-logs.sh: gathers what an issue report needs into one archive.
# Read-only: changes nothing, sends nothing. Paths under $HOME are shown as ~
# and the user name is replaced, so the archive can be attached as it is.
#
#   scripts/collect-logs.sh            # newest logs of the last 2 days
#   DAYS=7 scripts/collect-logs.sh     # a wider window
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/victory"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/victory"
DAYS="${DAYS:-2}"
OUT="$HOME/victory-report-$(date +%Y%m%d-%H%M)"
mkdir -p "$OUT/logs"
S="$OUT/summary.txt"

section() { printf '\n== %s ==\n' "$1" >> "$S"; }
run() { printf '$ %s\n' "$*" >> "$S"; "$@" >> "$S" 2>&1 || echo "(failed or missing)" >> "$S"; }

echo "collect-logs: gathering..." >&2

section "System"
run uname -r
[ -r /etc/os-release ] && grep -E '^(PRETTY_NAME|VERSION_ID)=' /etc/os-release >> "$S"
command -v rpm-ostree >/dev/null && rpm-ostree status --booted 2>/dev/null | grep -E 'ostree|Version' >> "$S"
grep -m1 'model name' /proc/cpuinfo >> "$S" 2>/dev/null
run free -h

section "GPU and driver"
if command -v nvidia-smi >/dev/null; then
    nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv >> "$S" 2>&1
fi
command -v vulkaninfo >/dev/null &&
    vulkaninfo --summary 2>/dev/null | grep -E 'deviceName|driverName|driverVersion|apiVersion' >> "$S"

section "d3dcompiler_47.dll"
# FileVersion from the VS_FIXEDFILEINFO block; 6.x cannot compile cs_5_1.
dll_version() {
    python3 - "$1" <<'PY'
import struct, sys
d = open(sys.argv[1], 'rb').read()
i = d.find(struct.pack('<I', 0xFEEF04BD))
if i < 0: print("version not found"); sys.exit()
ms, ls = struct.unpack_from('<II', d, i + 8)
print(f"{ms>>16}.{ms&0xFFFF}.{ls>>16}.{ls&0xFFFF}" + ("" if ms >> 16 >= 10 else "  TOO OLD (6.x: no cs_5_1, black world)"))
PY
}
for f in "${D3DCOMPILER_47:-$DATA/d3dcompiler_47.dll}" "$CACHE"/bases/*/target/x86_64-pc-windows-msvc/release/d3dcompiler_47.dll; do
    [ -f "$f" ] || continue
    printf '%s: ' "$f" >> "$S"; dll_version "$f" >> "$S" 2>&1
done

section "VIctory-linux checkout"
git -C "$ROOT" log -1 --format='%h %ci %s' >> "$S" 2>&1
echo "-- local changes:" >> "$S"; git -C "$ROOT" status --short >> "$S" 2>&1
echo "-- built bases:" >> "$S"; ls -1d "$CACHE"/bases/*/ 2>/dev/null >> "$S"

section "Session variables"
env | grep -E '^(VICTORY|PROTON|DXVK|VKD3D|WINE)' | sort >> "$S" || echo "(none)" >> "$S"

# Logs: only VIctory's own folders (the game's logs and crashes.log in the
# prefix's %LOCALAPPDATA%\victory, this checkout) and Proton's steam-*.log in
# the home folder itself; never the rest of $HOME (browsers, other apps).
# Newest first; the last 5000 lines of the 8 newest.
{
    find "$DATA" "$ROOT" -type f -name '*.log' -mtime "-$DAYS" -printf '%T@ %p\n' 2>/dev/null
    find "$HOME" -maxdepth 1 -type f -name 'steam-*.log' -mtime "-$DAYS" -printf '%T@ %p\n' 2>/dev/null
} | sort -rn | head -n 8 | cut -d' ' -f2- |
    while IFS= read -r f; do
        tail -n 5000 "$f" > "$OUT/logs/$(basename "$(dirname "$f")")-$(basename "$f")" 2>/dev/null
        echo "log: $f" >> "$S"
    done

# Anonymize: home folder and user name.
U="$(id -un)"
find "$OUT" -type f -exec sed -i -e "s#$HOME#~#g" -e "s#/var/home/$U#~#g" -e "s#\b$U\b#user#g" {} +

tar -czf "$OUT.tar.gz" -C "$HOME" "$(basename "$OUT")" && rm -rf "$OUT"
echo "collect-logs: $OUT.tar.gz (read summary.txt inside before attaching it)" >&2
