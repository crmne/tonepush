# TonePush

[![CI](https://github.com/crmne/tonepush/actions/workflows/ci.yml/badge.svg)](https://github.com/crmne/tonepush/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

An open-source editor for Line 6 HX-family devices and the Sonulab
StompStation PRO: one cross-platform GUI, one scriptable CLI, and reusable
protocol/client crates behind both. Hardware-tested against an HX Stomp on
firmware 3.80 and a StompStation PRO on firmware 1.5.12, 2.0.10 and 2.2.6.

![TonePush editing a preset on an HX Stomp: the pedal's presets in the sidebar, a wah, a drive, the selected amp and two cabs in parallel along the chain, the amp's twelve knobs beside its on/off switch and the controls on it, and the pedal's footswitches along the bottom](docs/screenshot.png)

Nothing here is derived from vendor source code. The HX protocol was
reconstructed by observing USB traffic; see [PROTOCOL.md](PROTOCOL.md) for the write-up,
[docs/_reference/opcodes.md](docs/_reference/opcodes.md) for the operation dictionary, and
[docs/_reference/model-catalog.md](docs/_reference/model-catalog.md) for the data formats HX Edit
ships.

## What it does

For HX devices, everything HX Edit does on an HX Stomp, verified operation by
operation against the hardware:

- **The signal chain, laid out like your pedalboard.** Splits branch the line and joins
  merge it, one lane per branch, with the endpoints showing where they are
  routed. Drag the fork or merge along the line to move where the path
  divides. Devices with two DSP paths get up to four lanes.
- **Editing.** Try models in any block's place from a searchable browser,
  hearing each on the pedal as you click and keeping or putting back the one
  you had; turn knobs with values formatted exactly as HX Edit formats them,
  bypass blocks, reorder the chain, clear slots. Footswitches, expression
  pedals, MIDI and snapshots each have their own view of what they control.
- **Presets.** Select, rename, **save**, copy, paste, import, export, and back
  up a whole setlist to a directory. A preset travels as the device's own
  document byte for byte, so nothing is lost in translation; re-encoding is
  verified byte-exact against a captured preset on every test run.
- **Editing the document.** Copy a block over another slot, copy a snapshot's
  settings while keeping its name, reorder, clear, and undo. The preset carries
  a directory of byte offsets into itself, so these were impossible until that
  table was decoded and could be recomputed.
- **Backups with a history.** The whole pedal is read when it connects (not
  again the same day if it still holds the same presets, impulse responses
  already backed up are not read again, and Skip leaves it for next time) and
  kept current after every save, and the copy it replaces is set aside first,
  with why: the pedal connecting, a setlist or presets being written, a
  restore. The pedal's Backups page compares any copy with the pedal now and
  puts one back whole.
- **Snapshots, setlists, tempo.** Switch, rename, and edit them.
- **Device settings.** The global namespace HX Edit's preferences write to,
  readable and writable by id (`tonepush setting`, `set-setting`).
- **Impulse responses.** Drop a WAV on the window; upload, list and clear
  verified end to end, including the checksum.
- **`.hlx` files.** Applied as ordinary parameter edits with a `--dry-run`
  preview, so a bad file costs one parameter, not the preset.
- **Live activity.** The editor follows what you do on the front panel.

For the StompStation PRO, TonePush keeps the same preset-list, signal-chain,
model-shelf and pedal-knob design instead of reproducing VoidX Control's UI:

- **Native live editing.** The pedal describes its own chain and every
  control. TonePush validates edits against that live schema, while using the
  same colored block tiles, category art and knob grid as the HX editor. On
  firmware 2.x the chain is drawn as the pedal routes it, with free positions,
  fixed blocks and parallel banks, and blocks can be added, moved, replaced,
  removed and run in parallel.
- **All device libraries.** Select, save, rename, reorder, import, export and
  clear presets; manage NAM amp and drive models; import/export mono IRs or
  pair two slots as a stereo WAV. Uploads are acknowledged chunk by chunk and
  read back in full before success is reported.
- **Verified backup and restore.** A private `.vxbundle` holds exact padded
  bytes for presets, both IR channels and every NAM slot plus safe global
  settings. Every size and SHA-256 is checked before use. Persistent GUI edits
  stay disabled until a current rollback bundle matches the connected pedal;
  the newest matching bundle is armed automatically on connection, or the
  check skipped to play straight away, with saving waiting. Refreshes
  reuse unchanged verified slots, and full reads batch strictly validated
  chunks instead of waiting for one USB round trip per chunk.
- **Conservative compatibility.** Reads work with self-described protocol
  data; writes are enabled only for the exact identity and firmware verified
  on hardware (`StompStation PRO`, CM4, `sspro`, firmware 1.5.x, 2.0.x or
  2.2.x; verified on 1.5.12, 2.0.10 and 2.2.6, with patch releases treated
  alike). Other firmware opens read only, with presets and knobs still live.

See [the StompStation PRO guide](docs/_guide/stompstation-pro.md) for the GUI,
CLI, file formats and rollback workflow. The independent VoidX implementation
uses the vendor's [public protocol documentation](https://www.voidxdevteam.com/voidx-control/voidx-protocol/)
and captures from our own device; no GPL client code is copied into TonePush.

Two things often assumed missing are not HX Edit features on an HX Stomp: the
tuner lives on the hardware, and Command Center is inert on a three-switch
device.

Every question the protocol write-up opened has an answer in it now, down to
the flag that turned out to mean "the tempo is not mine to set", identified by
patching its reply in flight and watching HX Edit's own display change. The
[PROTOCOL.md](PROTOCOL.md) write-up has the reasoning, the dead ends, and the
methods; what remains marked open needs a Helix Floor or LT on the bench, since
those opcodes are inert on an HX Stomp.

## Installing

On Linux and macOS, run:

```sh
curl -fsSL https://docs.tonepush.rocks/install | sh
```

On Linux it adds Plenty's signed package repository and installs TonePush,
with the `tonepush` command-line tool and the udev rule, so it updates with
your system; on a Mac it uses Homebrew. On Windows, run
`winget install crmne.TonePush` or the installer from the
[Download page](https://docs.tonepush.rocks/download/#windows). The repository
is also a Nix flake: `nix run github:crmne/tonepush` tries the editor. On
NixOS the installer installs nothing and prints the lines for your
configuration, which the [Download page](https://docs.tonepush.rocks/download/#nix)
explains. If none of
that fits, the Download page has
[every other way to install](https://docs.tonepush.rocks/download/#if-the-installer-doesnt-work).

To build from source instead:

```sh
./install.sh
```

That builds everything, puts `tonepush` on your PATH, and installs the editor:
a double-clickable app on macOS, a desktop entry on Linux.
`./install.sh --cli-only` skips the GUI, `--uninstall` removes it all again.
On NixOS it installs nothing; use `nix build` or `nix develop` in the checkout.

On Linux it also installs a udev rule, because without one a normal user cannot
open a USB device and the resulting permission error looks like a bug in this
program. Replug the device afterwards.

Building needs [Rust](https://rustup.rs). On Linux the GUI additionally needs
the X11/Wayland development packages any egui application does. On Debian or
Ubuntu: `libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.

### Updates

TonePush asks GitHub (`api.github.com`) once a day whether a newer release
exists, and nothing else leaves your machine for it. It mentions a release only
once its signature checks out. The foot of the sidebar then says so, and the
settings beside it give the details. The macOS app from the DMG, the Windows
installer, the AppImage, and the editor unpacked from a Linux or Windows
archive update themselves. A new version on the same major release downloads
in the background and installs the next time TonePush starts. If it does not
start, the old one comes back. **Restart to update** installs it right away. A
new major version waits for you, and so does every version once
**Install updates automatically** is off. Copies installed with the install
command, Homebrew, the AUR or a .deb/.rpm are left to that package manager, and
the settings show the command that updates them, with a **Copy** button. The
Flatpak bundle updates by installing the next version's bundle.

### Crash reports

Crash reports are off until you say otherwise. The editor asks once, on its
first run, and the settings beside the sidebar's foot have a **Crash reports**
switch; the choice is `crash_reports` in `~/.config/tonepush/config.json`, and
`TONEPUSH_CRASH_REPORTS=1` or `0` overrides it for one run.

When they are on and the editor panics, it sends one report to our own error
tracker, [Bugsink](https://www.bugsink.com) at `errors.plenty.is`, on a server
in Germany: where in TonePush's source code it happened (file, line, column),
the panic's message only if it was written in the source code (or the start of
one of Rust's own, such as "index out of bounds"), the TonePush version,
whether it is a development build, and the operating system's name, Linux
kernel version and processor architecture. Never your user or computer name,
the command line, environment variables, file, tone, preset, setlist or backup
names or contents, or your TonePush account. Paths in a report have your home
folder replaced with `~`. At most five reports of the same crash and thirty in
all go out an hour. Only Rust panics are reported, not native crashes.

Builds made with `TONEPUSH_CRASH_REPORTS_DSN=""` in the environment cannot send
crash reports at all.

### HX model names and pictures

Names, parameter ranges, value formatting and artwork come from HX Edit's own
data files, which are Line 6's and are **not** redistributed here. The editor
walks you through this on first launch: it copies from an installed HX Edit
automatically, and otherwise takes the HX Edit installer you download from
[line6.com/software](https://line6.com/software/), either the Mac .dmg or the
Windows .exe. Reading an installer needs 7-Zip on Linux and Windows
(`p7zip` on most distros); macOS uses its own hdiutil and pkgutil.

The same extraction exists as a script, for scripted setups:

```sh
tools/hxresources/extract.sh HX_Edit_3.82.dmg   # or the .exe
```

Everything degrades gracefully without this: the device still works, you just
see model numbers instead of names and no pictures.

## Using it

**Quit HX Edit first.** It claims the vendor USB interface exclusively, and so
does this; only one editor can talk to the device at a time.

```sh
tonepush list             # find attached devices
tonepush info             # identity and firmware
tonepush presets          # every preset by name
tonepush select 7         # load index 7, which the device labels 03B
tonepush chain            # the signal chain, named, with values
tonepush topology         # the chain as it is wired, one row per branch
tonepush set 4 Drive 5.0  # set a parameter by name, in displayed units
tonepush enable 4 off     # bypass a block
tonepush snapshot 2       # switch snapshot
tonepush move 4 5         # reorder blocks
tonepush save             # commit the edit buffer; without this, edits are lost
tonepush backup tone.bin  # the loaded preset, byte for byte
tonepush restore tone.bin # and back again
tonepush backup-all dir/  # every preset in the setlist, one file each
tonepush copy-block 1 3   # copy a block over another slot
tonepush copy-snapshot 1 2
tonepush route 0 "Return" # route an input or output
tonepush setting 203      # read a device setting; set-setting writes
tonepush export tone.json # human-readable export, for diffing
tonepush import a.hlx --dry-run   # preview an .hlx; needs no hardware
tonepush rename 7 "New Name"
tonepush watch            # stream front-panel activity
tonepush models           # browse the catalog; needs no hardware
tonepush-gui              # the editor
```

On macOS and Linux, a running TonePush editor can own the HX connection
for the CLI. Start both with the same `TONEPUSH_GUI_SOCKET` value:

```sh
socket_dir=$(mktemp -d)
export TONEPUSH_GUI_SOCKET="$socket_dir/cli.sock"
tonepush-gui &
# Once the editor shows the HX device is connected:
tonepush select 20B
tonepush tempo 111
```

Use an absolute socket path in a private directory owned by your account.
With this variable set, HX commands run on the editor's USB session and the
window refreshes when a command or batch finishes. `watch` follows device
notifications without holding up other commands. Relative file arguments
resolve from the CLI's working directory. Direct USB access is available when
the variable is unset. Offline and StompStation PRO commands still run in the
CLI. The editor only takes commands from the account running it. Close the
editor to remove the socket; one left behind by an editor that did not close
cleanly is replaced the next time it starts.

StompStation PRO commands live under `tonepush pro`, so the two devices'
different slot conventions cannot be confused:

```sh
tonepush pro info
tonepush pro list presets
tonepush pro select 1
tonepush pro set 'root\app\amp\gain' 42
tonepush pro export amps 1 my-amp.nam
tonepush pro export-stereo-ir 1 2 room.wav
tonepush pro backup stompstation.vxbundle
```

Run `tonepush pro --help` for the guarded import, save, rename, move, clear and
restore commands.

Preset indices are zero-based within a setlist: index 7 is `03B` on an HX
Stomp, with three presets to a bank, and `02D` on an HX Effects, with four.
Parameter values are typed in the units HX Edit displays (`5.0` on a knob shown
0..10, `100` on a percentage, `Limit` on a switch) and converted for you.

The CLI also decodes captured USB logs with no hardware attached:

```sh
tonepush decode captures/01-connect-and-sync.log
```

## The workflow

The pedal is where you make a tone, because it is where you hear it. The library
is where tones live afterwards, on your computer, outliving any slot on any
device. A setlist is a whole pedal kept as one thing.

That gives a loop worth naming:

1. **Make a tone on the pedal.** Swap blocks, turn knobs, reorder the chain. The
   editor writes the pedal's scratch buffer, so everything is audible at once
   and nothing is permanent until you save.
2. **Keep the ones worth keeping.** Each preset's menu in the list keeps it in
   your library, whole: the device's own document, so the snapshots and the
   routing come too.
3. **Build a setlist.** Get the pedal holding the presets you want, in the order
   you want, then click the computer icon at the top of the preset list. That records
   every slot the connected pedal provides and what is in it.
4. **Play it back.** One button puts a setlist onto the pedal again, after
   saying slot by slot what it replaces, or you can send a single preset out of
   one into the slot it came from.

Changing a setlist later means putting it back on the pedal, editing there,
keeping the changed tones to the library, and capturing a new setlist. A setlist
is not edited in place. That is deliberate: it is a record of a rig that worked
on a particular night, and a record you can edit is not a record.

Nothing in the library is a lock-in. Tones are byte-exact pedal preset
documents in a plain folder, and setlists are small JSON files beside them. A
Tone can be written out as `.hlx` for Line 6 or `.vxpreset` for the PRO (the
TonePush extension for VoidX's raw preset payload), with a manifest that keeps
its Song facts and device-native Tone facts separate. Publishing creates the
Song first, then adds the Tone.

## Layout

| Crate | What it is |
|---|---|
| `crates/hx-proto` | Pure codec: framing, channels, MessagePack RPC, preset documents. No I/O, no dependencies. |
| `crates/hx-catalog` | Reads HX Edit's model catalog for names, ranges and value formatting. |
| `crates/hx-usb` | USB transport built on [`nusb`](https://crates.io/crates/nusb). Owns the session and its bookkeeping. |
| `crates/voidx-proto` | Pure NUL-frame/VoidX command, schema, preset and blob codec. No I/O. |
| `crates/voidx-client` | Transport-independent ordered session, serial discovery, typed PRO operations, conversion and verified backup/restore. |
| `crates/tonepush-cli` | The `tonepush` command-line application, using the protocol/client crates below it. |
| `crates/tonepush-gui` | The shared TonePush editor design plus device-specific HX and PRO workers, on egui/eframe. |

The `hx-` prefix is descriptive, the protocol layer *for HX devices*, the way
`rust-openssl` describes what it talks to. `hx-proto` has no dependencies at
all, which keeps it usable from a test, a capture decoder, or an Android shim
without dragging a transport along.

| Platform | State |
|---|---|
| macOS, Linux, Windows | Works. HX uses pure-Rust `nusb`; the PRO uses its USB CDC serial port. |
| Android | Reachable but not wired up: the USB Host API hands over a file descriptor, which `nusb` can adopt, and the GUI already runs on eframe. |
| iOS | Not possible. The protocol lives on a vendor USB interface, and iOS gives third-party apps no raw USB access, and none of it is reachable over class-compliant MIDI either. |

## Updating dependencies

Dependency updates are an explicit local maintenance action, not a scheduled
bot. Start with a clean working tree and run:

```sh
./tools/update-dependencies.py
```

The command raises direct Cargo and Ruby constraints across incompatible
release lines, refreshes both lockfiles, updates the pinned Rust and Ruby
toolchains and numeric GitHub Action versions, then runs the Rust tests and
lints, builds and loads the Ruby gem, and builds the documentation. Review the
result with `git diff` before committing it. If an incompatible update needs a
source migration, the failed check and all dependency changes are left in the
working tree to fix together. `--no-verify` is available when only the update
step is wanted.

## Handle with care

StompStation PRO persistent operations require an explicit confirmation and a
verified rollback bundle representing the pedal's current state. TonePush
keeps backups private because the self-described schema can include sensitive
system values. A timeout poisons the ordered session: reconnect before another
command rather than guessing where the firmware's reply stream is.

For Line 6 devices, these units can lock up hard enough to need their **9V
adapter pulled**; a USB replug is not enough:

An HX device is externally powered and keeps its
session across re-enumeration. When it happens, HX Edit cannot connect either.

Every lock-up during development traced back to the client, not the hardware,
and each cause is now understood, avoided, and pinned by a regression test: the
big one was leaving the device nowhere to put the notifications it streams
unasked, which silently backs up its queues until writes time out. Never call
USB reset either: the device leaves the bus and does not come back.
[PROTOCOL.md](PROTOCOL.md) has the full post-mortem, including how to tell a
wedged device from a stale host-side backlog that looks identical.

The unit tests need no hardware. The twelve that exist to keep your device safe
do:

```sh
cargo test -p hx-usb -- --ignored --test-threads=1
```

They drive the device the way the editor does (reading in a loop, sweeping a
knob, clicking through blocks, switching presets and snapshots, IR round trips,
writing preset documents back), each ending by asserting the device still
answers on both channels, and some by reconnecting from scratch.
`--test-threads=1` is not optional: the device serves one session at a time.

## Reverse-engineering tools

`tools/hxsniff` captures HX Edit's own traffic. macOS on Apple Silicon cannot
sniff USB without disabling SIP, so instead it interposes the libusb that HX
Edit bundles, which yields exact message boundaries and complete buffers. It
works on a *copy* of the app bundle and never modifies the installed one.

```sh
tools/hxsniff/run.sh                                   # launch instrumented HX Edit
tools/hxsniff/act.sh "LABEL" 426 120                   # click, tagging the capture
tools/hxsniff/decode.py      ~/.cache/hxsniff/hxsniff.log --stats
tools/hxsniff/reassemble.py  ~/.cache/hxsniff/hxsniff.log --chan 1080:03ed
tools/hxsniff/attribute.py   ~/.cache/hxsniff/hxsniff.log
```

`capture.sh` runs a whole scenario end to end: it launches the instrumented
editor, walks you through the clicks one at a time, and marks the log before
each one so `attribute.py` can say which messages a given click produced.

```sh
bash tools/hxsniff/capture.sh backup     # a full read  (opcode 109)
bash tools/hxsniff/capture.sh restore    # a full write (op 109's inverse)
bash tools/hxsniff/capture.sh ir         # IR import, export, copy, clear
bash tools/hxsniff/capture.sh globals    # every device setting HX Edit exposes
bash tools/hxsniff/capture.sh enums      # the value lists those two only sampled
bash tools/hxsniff/capture.sh partition  # restore one kind of object at a time
bash tools/hxsniff/capture.sh library    # favorites, setlists, preset files
bash tools/hxsniff/capture.sh assign     # the Bypass/Controller Assign page
DRY=1 bash tools/hxsniff/capture.sh ir   # read the steps through first
```

The IR scenario imports the probe files `make-irs.py` writes - a ramp whose
every sample encodes its own index, a staircase of powers of two, a stereo pair
with the channels opposite in sign, and one file over both the length and rate
limits - so sample bytes are identifiable in a reply stream we cannot yet frame.

`tools/midiprobe` and `tools/usbprobe` cover the MIDI and USB-descriptor sides;
`tools/hxpower` power-cycles a wedged device through a Home Assistant smart
plug, which pairs well with the hardware test suite. The `captures/` directory
holds the annotated captures the protocol documentation was reconstructed from.

## Packaging maintenance

Release packaging uses the [native-packages](https://rubygems.org/gems/native-packages) gem. macOS release builds automatically sign and notarize when the Apple CI credentials are configured. `native-packages.yaml` declares packages and downstream repositories; native recipes and installation assets live in `packaging/`; see [PACKAGING.md](PACKAGING.md) for local commands and CI behavior.

## License

MIT. See [LICENSE](LICENSE).

"Line 6", "Helix", "HX Stomp" and "HX Edit" are trademarks of Yamaha Guitar
Group. This project is not affiliated with or endorsed by them; the names are
used only to describe the hardware it talks to.

## Prior art

- [`kempline/helix_usb`](https://github.com/kempline/helix_usb): Python; the
  deepest previous effort, and the first to find the multi-channel structure.
- [`allansomensi/openhx`](https://github.com/allansomensi/openhx): Rust; lists
  and selects presets.
- [`AntonyCorbett/HelixBackupFiles`](https://github.com/AntonyCorbett/HelixBackupFiles)
  and [`frankdeath/hx-tools`](https://github.com/frankdeath/hx-tools): file
  formats.
