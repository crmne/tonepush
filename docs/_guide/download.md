---
title: Download
description: Get TonePush for macOS, Windows, or Linux, with install instructions for each.
nav_order: 1
---

{% assign v = site.tonepush_version %}
{% assign base = "https://github.com/crmne/tonepush/releases/download/v" | append: v %}

The current version is **v{{ v }}**.

## Linux

Run this in a terminal:

```sh
curl -fsSL https://docs.tonepush.rocks/install | sh
```

It adds Plenty's signed package repository to apt, dnf, zypper or pacman and
installs TonePush, so it updates with the rest of your system. It works on
Debian, Ubuntu, Fedora, openSUSE, Arch and the distributions built on them,
and prints each command as it runs it. To see the commands without running
them, add `-s -- --dry-run` after `sh`. On NixOS it installs nothing and
prints the lines for your configuration, as under [Nix](#nix).

The package brings the editor, the `tonepush` command-line tool, a desktop
entry and the udev rule that lets you open the pedal without root. Replug the
pedal once after installing. TonePush needs glibc 2.39 or newer: Ubuntu
24.04, Debian 13, Fedora 40 or a newer release of each.

## macOS

Run the same command in Terminal:

```sh
curl -fsSL https://docs.tonepush.rocks/install | sh
```

With [Homebrew](https://brew.sh) it installs the TonePush app through
Homebrew. Without it, use the [Mac disk image](#mac-disk-image). One app runs
on both Apple Silicon and Intel. For the `tonepush` command-line tool too, run
`brew install crmne/tap/tonepush`.

## Windows

Run this in a terminal:

```powershell
winget install crmne.TonePush
```

Or download and run the installer. Most PCs want the first one; the second is
for Windows on ARM, such as Surface and other Snapdragon machines:

- [tonepush-v{{ v }}-x86_64-pc-windows-msvc.msi]({{ base }}/tonepush-v{{ v }}-x86_64-pc-windows-msvc.msi)
- [tonepush-v{{ v }}-aarch64-pc-windows-msvc.msi]({{ base }}/tonepush-v{{ v }}-aarch64-pc-windows-msvc.msi)

It needs no administrator rights, puts TonePush in the Start menu and installs
the `tonepush` command-line tool beside it. SmartScreen may warn about an
unknown publisher on first run: choose More info, then Run anyway.

## If the installer doesn't work

These install one release by hand. Every file is listed with its SHA-256 in
[checksums.txt]({{ base }}/checksums.txt). Older versions are on the
[releases page](https://github.com/crmne/tonepush/releases).

### Mac disk image

[Download for Mac]({{ base }}/tonepush-v{{ v }}-macos-universal.dmg), open it
and drag **TonePush** to Applications. It is notarized by Apple, so it opens
with a double-click. The disk image also carries the `tonepush`
command-line tool; copy it somewhere on your PATH if you want it.

### Windows ZIP

To run TonePush without installing it, unpack an archive and run
`tonepush-gui.exe`:

- [tonepush-v{{ v }}-x86_64-pc-windows-msvc.zip]({{ base }}/tonepush-v{{ v }}-x86_64-pc-windows-msvc.zip)
- [tonepush-v{{ v }}-aarch64-pc-windows-msvc.zip]({{ base }}/tonepush-v{{ v }}-aarch64-pc-windows-msvc.zip)

### Debian and Ubuntu

- [tonepush_{{ v }}_amd64.deb]({{ base }}/tonepush_{{ v }}_amd64.deb) ·
  [tonepush_{{ v }}_arm64.deb]({{ base }}/tonepush_{{ v }}_arm64.deb)

```sh
sudo apt install ~/Downloads/tonepush_{{ v }}_amd64.deb   # or _arm64.deb
```

### Fedora and openSUSE

- [tonepush-{{ v }}-1.x86_64.rpm]({{ base }}/tonepush-{{ v }}-1.x86_64.rpm) ·
  [tonepush-{{ v }}-1.aarch64.rpm]({{ base }}/tonepush-{{ v }}-1.aarch64.rpm)

```sh
sudo dnf install ~/Downloads/tonepush-{{ v }}-1.x86_64.rpm   # or .aarch64.rpm
```

The DEB and the RPM both set up the udev rule and desktop entry.

### Arch Linux

TonePush is also in the AUR:

```sh
yay -S tonepush-bin      # the released build, ready made
yay -S tonepush          # the release, built from source
yay -S tonepush-git      # built from the latest commit
```

### Flatpak

Download the bundle for your machine and install it:

- [tonepush-{{ v }}-x86_64.flatpak]({{ base }}/tonepush-{{ v }}-x86_64.flatpak) ·
  [tonepush-{{ v }}-aarch64.flatpak]({{ base }}/tonepush-{{ v }}-aarch64.flatpak)

```sh
flatpak install --user ~/Downloads/tonepush-{{ v }}-x86_64.flatpak   # or -aarch64
```

It runs in Flatpak's sandbox, with the network, your display and your USB
devices. A Flatpak cannot install the udev rule, so add it as shown under
[Other distributions](#other-distributions), then replug the pedal.

### AppImage

- [tonepush-{{ v }}-x86_64.AppImage]({{ base }}/tonepush-{{ v }}-x86_64.AppImage) ·
  [tonepush-{{ v }}-aarch64.AppImage]({{ base }}/tonepush-{{ v }}-aarch64.AppImage)

Make it executable and run it. It needs glibc 2.39 or newer, and the udev rule
under [Other distributions](#other-distributions) to reach the pedal.

### Other distributions

- [tonepush-v{{ v }}-x86_64-unknown-linux-gnu.tar.gz]({{ base }}/tonepush-v{{ v }}-x86_64-unknown-linux-gnu.tar.gz)
- [tonepush-v{{ v }}-aarch64-unknown-linux-gnu.tar.gz]({{ base }}/tonepush-v{{ v }}-aarch64-unknown-linux-gnu.tar.gz)

Unpack it and put the two binaries on your PATH. They need glibc 2.39 or
newer. Install the packaged udev rule so you can open the device without root:

```sh
sudo install -m644 packaging/udev/70-line6-hx.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Then replug the pedal once. For the first-launch extraction of HX Edit's
model data, install `p7zip` too.

### Nix

The repository is a [flake](https://github.com/crmne/tonepush). Try the
editor without installing it, or install it for you alone:

```sh
nix run github:crmne/tonepush
nix profile install github:crmne/tonepush
```

On NixOS, add the flake to your inputs:

```nix
inputs.tonepush.url = "github:crmne/tonepush";
inputs.tonepush.inputs.nixpkgs.follows = "nixpkgs";
```

The second line builds TonePush with your system's nixpkgs. The window draws
through your system's graphics driver, which only loads into a program built
with the same or a newer C library, so a TonePush built with an older nixpkgs
than your system's cannot open its window.

Then install the package, and its udev rule so you can open the pedal without
root:

```nix
environment.systemPackages = [
  inputs.tonepush.packages."${pkgs.stdenv.hostPlatform.system}".default
];
services.udev.packages = [
  inputs.tonepush.packages."${pkgs.stdenv.hostPlatform.system}".default
];
```

Run `sudo nixos-rebuild switch` and replug the pedal. The package brings the
editor (`tonepush-gui`, which `nix run` starts), the `tonepush`
command-line tool, a desktop entry, and 7-Zip for reading an HX Edit
installer. On other Linux distributions with Nix, install the udev rule as
shown under [Other distributions](#other-distributions).

On a Mac, the package holds `TonePush.app` and both commands. With
nix-darwin, add it to `environment.systemPackages` and set
`environment.pathsToLink = [ "/Applications" ];`, and the app appears in
`/Applications/Nix Apps`. Nix builds TonePush from source, from the latest
commit on `main`, on Linux and Apple Silicon Macs.

### Build from source

Any platform, with [Rust](https://rustup.rs) installed:

```sh
git clone https://github.com/crmne/tonepush
cd tonepush
./install.sh
```

Packagers should read
[PACKAGING.md](https://github.com/crmne/tonepush/blob/main/PACKAGING.md),
which covers offline builds from the vendored-dependencies archive.

## Updating

TonePush asks GitHub once a day whether a newer version exists; nothing else
is sent. It mentions a new version only once that version's signature checks
out. The foot of the sidebar then says so in amber (for example **0.12.0 is
out**). Click it, or the settings button beside it, for the details.

- **The install command on Linux, Homebrew, the AUR, .deb or .rpm:** update
  through your package manager. The settings show the command that updates
  your copy, with a **Copy** button. TonePush never runs it for you.
- **The Windows installer, the Mac disk image, the AppImage, and the Windows
  and Linux archives:** TonePush updates itself. A new version on the same
  major release downloads in the background, is checked against its release
  signature, and installs the next time TonePush starts. If the new version
  does not start, the previous one comes back. To update straight away, click
  **Restart to update**. A new major version (1.0 after 0.x) waits until you
  click **Update to**. To be asked about every version, set **Install updates
  automatically** to **Off** in the settings. From an archive only the editor
  updates itself: keep `tonepush-portable.txt` next to `tonepush-gui`, and
  replace the `tonepush` command-line tool from a new archive when you want it
  newer too.
- **The Flatpak bundle:** install the next version's bundle the same way; it
  replaces the one you have.
- **Nix:** run `nix flake update tonepush` and rebuild, or
  `nix profile upgrade` for a profile install. TonePush leaves a copy in the
  Nix store to Nix.

## After installing

Whichever route you took, finish with [Getting Started](/getting-started/):
one extraction step gives you model names and artwork, and there are a few
things worth knowing before your first edit.
