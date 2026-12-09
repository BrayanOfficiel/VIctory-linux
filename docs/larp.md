# larp

[larpcity/larp](https://github.com/larpcity/larp) is a modified VIctory with
its own Linux launcher (`linux/run.sh`, under Proton). This repository
publishes a build of it with a few changes, as patches over a fixed commit of
larp. It is not an official LarpCity build: those come only from larp's own
releases.

## What the patches change

The base is larp `e6e2350` (release `v1.2.6-linux-rc.1`). The patches are in
`scripts/bases/larp/` and apply in order.

| Patch | Change |
| --- | --- |
| `01` | larp's pull request 2307: fixes for FSR 3.1 frame generation (screen edges, the car, its shadow) |
| `02` | Button prompts follow the device in use, keyboard or controller |
| `03` | `keybinds.conf` is read on top of `controls.ini`. A button the file names takes its keys from the file, and its `F10` row says so. A button the file leaves out keeps `controls.ini` and `F10` |
| `04` to `08` | The keybinds editor (`keybinds-editor.exe`), by dapsvi, ported from this repository. It starts from a file without button lines and shows `F10` for a button the file does not name |
| `09` | A key the file gives to a button while `controls.ini` still uses it elsewhere is reported in the log and on the `F10` row |
| `10` | The second keys that had no `F10` row have one |
| `11`, `12` | The example file's heading, and the file `linux/keybinds-editor.sh` edits |

The trigger smoothing of `keybinds.conf` applies at the wheel and at the
controls of an aircraft only.

## Install the published build

The release of this repository named after larp holds the files this build
changes: `bin/larp.exe`, `bin/keybinds-editor.exe`, `linux/` and
`docs/keybinds.example.conf`.

1. Download larp's `larp-v1.2.6-linux-rc.1-linux-FULL.zip` from
   [its releases](https://github.com/larpcity/larp/releases) and extract it.
2. Extract this repository's archive over the `Larp` folder, replacing files.
3. Follow `README-LINUX.txt` in that folder (`linux/setup.sh`, then
   `linux/run.sh`).

`linux/keybinds-editor.sh` opens the editor under the same Proton.

## Build it

```sh
src="$(scripts/larp.sh)"
cd "$src"
bash linux/build.sh --check-deps
bash linux/build.sh
```

`scripts/larp.sh` fetches larp at the fixed commit into
`~/.cache/victory/bases`, applies the patches and prints the folder.
`linux/build.sh` is larp's own script. It needs cargo-xwin and `dxc`, and
`--check-deps` lists what is missing. It writes `larp.exe` and
`keybinds-editor.exe` under `target/x86_64-pc-windows-msvc/release/`.

## Tested

RX 6950 XT (RADV, Mesa 26.3.1), CachyOS, Proton Experimental
`11.0-20261203b`, 2026-12-08, by the repository's owner: the title plays, a
`keybinds.conf` made while playing is read at once, its buttons show as
locked in `F10`, and the editor shows `F10` for the others. Not run on an
NVIDIA card. `linux/keybinds-editor.sh` was checked with a stand-in for
`umu-run` and not under Proton. The editor itself was run under Wine.
