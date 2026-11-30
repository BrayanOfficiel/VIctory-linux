#!/usr/bin/env bash
# NVIDIA cards: KyleS98's VIctory-Neo.
#
#   ./run-nvidia.sh <game folder, or the title's exe> [more `victory run` options]
#
# The same as run.sh with VICTORY_BUILD=victory-neo (see run.sh and
# docs/linux-proton.md); VICTORY_BUILD=victory-corgi gives the build before.
export VICTORY_BUILD="${VICTORY_BUILD:-victory-neo}"
exec "$(dirname "$0")/run.sh" "$@"
