# larp

[larpcity/larp](https://github.com/larpcity/larp) is a modified VIctory with
its own Linux launcher (`linux/run.sh`, under Proton). This repository
publishes a build of it with a few changes, as patches over a fixed commit of
larp. It is not an official LarpCity build: those come only from larp's own
releases.

## What the patches change

The base is larp `8e011c6` (release `v1.3.1-linux-rc.4`). The patches are in
`scripts/bases/larp/` and apply in order.

| Patch | Change |
| --- | --- |
| `01` | larp's pull request 2307: fixes for FSR 3.1 frame generation (screen edges, the car, its shadow) |
| `02` | larp's pull request 5573, merged in larp after this release: a command allocator that was reset stays with its thread |
| `03` | larp's pull request 4460, open in larp: under Wine, command allocators are let go once the card runs short of memory. Without it the title's memory on the card grows with play time until the frame rate falls (larp's issue 4110) |
| `04` | `keybinds.conf` is read on top of `controls.ini`. A button the file names takes its keys from the file, and its `F10` row says so. A button the file leaves out keeps `controls.ini` and `F10`. The right stick's keys are larp's own `right_stick_*` |
| `05` to `09` | The keybinds editor (`keybinds-editor.exe`), by dapsvi, ported from this repository. It starts from a file without button lines and shows `F10` for a button the file does not name |
| `10` | A key the file gives to a button while `controls.ini` still uses it elsewhere is reported in the log and on the `F10` row |
| `11` | The second keys that had no `F10` row have one |
| `12`, `13` | The example file's heading, and the file `linux/keybinds-editor.sh` edits |
| `14` to `19` | The mouse settings of `keybinds.conf` act on larp. `MouseSensitivity` sets the look sensitivity, where 0.1 is larp's own (`F10` at 1.00). `Mouse = off` stops the mouse from turning the camera and keeps its buttons. `MouseSmoothing` also trails larp's direct camera. The `F10` sensitivity row says when the file holds it, and the editor shows its mouse boxes |
| `20`, `21` | The file's reader and writer move to `larp-core`, shared by larp and the editor. The editor reads an action written twice by its last line, as larp plays it |
| `22` | `linux/keybinds-editor.sh` opens the Windows editor while the title runs. Proton's default verb waited for the title to close |
| `23` to `26` | The editor shows, dimmed, the keys larp plays for a button the file does not name. larp writes them to `keybinds.f10.conf` beside `keybinds.conf` |
| `27`, `28` | A Linux build of the editor, made by `linux/build.sh` and opened by `linux/keybinds-editor.sh` without Proton. The Windows one under Proton stays as the fallback |
| `29` | At the wheel, the horn, radio and headlights rows of `controls.ini` give up a key that `keybinds.conf` binds to the left stick or to a trigger. Such a key kept driving and did both |
| `30` | `linux/run.sh` no longer sets the upscaler's mode, which the environment fixed in `F10`. The row is the settings menu's, and larp's own default (performance) applies until it is chosen |
| `31` | `Shift` or `Ctrl` that `keybinds.conf` binds to a button which does not hold it in `controls.ini` keeps that button at the wheel and stops leaning. larp takes both keys to lean there and dropped the button, so a phone or a garage could not be left from a seat |

The trigger smoothing of `keybinds.conf` applies at the wheel and at the
controls of an aircraft only. Button prompts follow the device in use through
larp's own `LARP_PROMPTS=auto`, which replaces the patch the 1.2.6 build
carried for it.

## Install the published build

```sh
curl -fsSL https://raw.githubusercontent.com/BrayanOfficiel/VIctory-linux/main/scripts/install-larp.sh | bash
```

`scripts/install-larp.sh` downloads larp's `larp-v1.3.1-linux-rc.4-linux-FULL.zip`
and this repository's archive of the files the build changes, checks both
against their SHA-256, extracts the second over the first into `~/Games/Larp`
and runs larp's `linux/setup.sh`. It adds a launcher to the applications menu
and to the desktop folder, and leaves an existing launcher alone.

| Option | Effect |
| --- | --- |
| `--dir <folder>` | Where the `Larp` folder goes |
| `--game <path>` | The title's executable or its folder, saved for `linux/run.sh` in `~/.config/larp/linux.env` unless one is saved already |
| `--name <name>`, `--icon <file>` | The launcher's name and picture |
| `--no-shortcut`, `--no-setup` | No launcher, no `linux/setup.sh` |

To pass options, download the script and run it, or end the line above with
`bash -s -- --game /path/to/the/title`.

The launcher needs the title's path saved. `linux/run.sh /path/to/the/title`
starts it without one, and `linux/keybinds-editor.sh` opens the editor: the
Linux one in `bin/keybinds-editor`, which needs no Proton and opens while the
title runs, or the Windows one under the same Proton if that one does not
start.

By hand, the same result: extract larp's archive, extract this repository's
(release `larp-v1.3.1-linux-rc.4-4`: `bin/larp.exe`, `bin/keybinds-editor.exe`,
`bin/keybinds-editor`, `linux/` and `docs/keybinds.example.conf`) into its
`Larp` folder, replacing
files, then follow `README-LINUX.txt` there.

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
`11.0-20261203b`, 2026-12-12, by the repository's owner, at 3840x2160 with
the Series X profile, HDR and no frame generation. The title plays, and
`keybinds.conf` is read at start. Over 70 minutes of play the title's memory
on the card stays between 11.2 and 12.5 GB of the card's 16 GB, at 33 to 45
frames a second over five-minute spans. On larp 1.2.6 without patches `02`
and `03`, on the same machine on 2026-12-09, it reached 15.3 GB and 9 frames
a second after 50 minutes. The first start makes the pipeline cache again,
five and a half minutes on this machine.

Not run on an NVIDIA card. Not seen on this build: a `keybinds.conf` changed
while playing, the `F10` rows, and the editor under Proton. The editor's own
tests pass under Wine. The run used a `bin/shader-replace` folder compiled
locally from larp's sources, where an install keeps the official one.
`scripts/install-larp.sh` was run against both archives without
`linux/setup.sh`. `scripts/tests/install-larp.test.sh` runs it against
stand-in archives in a throwaway home.

Patches `14` to `31` (releases `larp-v1.3.1-linux-rc.4-2` to `-4`,
2026-12-12) were published before a run in the title. On the same machine, by the
repository's owner: larp's tests under Wine pass (`larp-core` 75,
`keybinds-editor` 27, `larp-hle` 469 with the one failure that needs NTFS),
`linux/tests/keybinds-editor.sh` and `linux/tests/upscaler-mode.sh` pass, and
`linux/build.sh` builds the three programs. With patch `31`, `larp-hle` has
475 passing tests. The Linux editor was opened by the package's
`linux/keybinds-editor.sh` in a headless gamescope: it shows the keys of the
buttons the file leaves out, and a click on a box followed by a key writes
the line. The Windows editor under Proton Experimental opened beside another
program holding the prefix once the script set Proton's verb, with an editor
as that other program and not the title.

Not seen for these patches: the mouse settings while playing, the `F10`
sensitivity row, the radio key and `Shift` at the wheel, the `F10` upscaler mode row, `keybinds.f10.conf` written by a running title, the Linux
editor on a real desktop, on an NVIDIA card or on another distribution (it
is linked against CachyOS's libraries, and the script falls back to the
Windows editor if it does not start).
