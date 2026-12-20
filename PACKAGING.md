# Packaging

[`native-packages.yaml`](native-packages.yaml) is the packaging configuration:
it pins the shared CLI and nFPM versions and declares the macOS DMG target,
Linux amd64/arm64 inputs, DEB/RPM/AppImage contents, dependencies, recipe templates and
downstream repositories. The Linux packaging workflow selects only the Linux
targets; the release workflow's native macOS job builds the DMG target.
Application assets and native recipes stay in `packaging/`.

```sh
gem install native-packages --version 0.17.0
native-packages validate
native-packages doctor
native-packages build --release v1.2.3
```

Replace `v1.2.3` with an existing stable application release. Local use also
requires nFPM 2.47.0, `bsdtar`, `readelf` and, for the AppImage,
`mksquashfs` (squashfs-tools); AUR generation needs `makepkg`
or Docker. CI installs its tooling. To package local release archives, put
every configured input and recipe asset under `dist/`, then run
`native-packages build --version 1.2.3`. Outputs go to
`dist/packages/1.2.3`; use `--output` for a fresh destination when rebuilding.

Stable tags run the existing native build jobs first. After binaries and
`checksums.txt` are published, the shared workflow verifies their hashes,
builds the configured packages, and attaches them to the GitHub release.
Configured recipes are attached as an archive. Package checksums are separate
from the original binary checksums. PR validation never publishes.
Prerelease tags run the same jobs with fewer packages and destinations; see
[Prereleases](#prereleases).

Review or publish an existing build with the same installed CLI:

```sh
native-packages publish --from dist/packages/1.2.3 --to github
native-packages repositories
native-packages status --offline
```

For applications with configured AUR or Homebrew destinations, stage the
recipes with `native-packages stage TARGET dist/packages/1.2.3/recipes`,
inspect `native-packages diff TARGET`, run native package validation, and
publish with `native-packages publish TARGET`. These destinations use ignored
managed Git clones, recorded in this application's YAML configuration.
AUR automation needs `PUBLISH_AUR=true`, `AUR_SSH_KEY` and `AUR_KNOWN_HOSTS`;
Homebrew automation needs `PUBLISH_HOMEBREW=true` and
`HOMEBREW_TAP_GITHUB_TOKEN`. Enable only configured destinations.

The native macOS target, Windows and Flatpak build steps remain responsible
for their native artifacts. Additional nFPM formats require suitable platform
inputs and dependencies; adding a format does not port the application.
See the [shared CLI documentation](https://github.com/crmne/native-packages/tree/v0.11.0)
for commands and supported formats.

To upgrade the tool, change `tool.version` in `native-packages.yaml`, the
matching immutable workflow reference, and any release-job gem installation
pin together. Applications need no packaging Gemfile, lockfile or Ruby wrapper.

## Prereleases

A tag with a `-` (`v1.2.3-beta.1`, also `-alpha.N` and `-rc.N`) runs the
release workflow as a prerelease: every binary is built, signed and notarized
as for a stable release, and the GitHub release is marked a prerelease, so it
is never the latest one. Its notes are
`packaging/release-notes/v1.2.3-beta.1.md` if committed, else one line naming
the tag.

Its Linux packages are DEB, RPM, Arch and AppImage, built from the same
[`native-packages.yaml`](native-packages.yaml), attached to the prerelease
and, while `PUBLISH_HOSTED` is true, published to the **beta channel** of the
repositories at pkgs.plenty.is. The beta channel is a repository of its own in
each stable one's `beta/` folder (`apt/beta`, `rpm/beta`, `arch/beta`), named
`plenty-beta` and signed by the same key. A prerelease goes there alone; a
stable release goes to stable and then to beta, so beta always offers the
newest build of either kind. `beta: true` on `apt`, `dnf` and `pacman` turns
it on, with `release.prereleases: true`.

Nobody gets a prerelease without asking: the stable repositories, the Flatpak
repository, the AUR, the Homebrew tap and the docs site never see one. A
prerelease has no Flatpak bundle, AUR recipe or Homebrew cask or formula:
native-packages leaves those to stable releases and says so in the build's
log. `docs/install` adds the stable repositories only; a machine reads the
beta ones once `plenty-beta` is added by hand, from
`https://pkgs.plenty.is/apt/beta`, `/rpm/beta` or `/arch/beta`.

The repositories are shared with Plenty's other apps. Every app that publishes
there must use native-packages 0.16.1 or later, or its stable release indexes
the beta RPMs into the stable repository.

Delete a test prerelease with `gh release delete v1.2.3-beta.1 --cleanup-tag`.
That leaves its packages in the beta repositories.

## Upstream Release Assets

Each tagged release publishes:

- `tonepush-v<version>-x86_64-unknown-linux-gnu.tar.gz`
- `tonepush-v<version>-aarch64-unknown-linux-gnu.tar.gz`
- `tonepush-v<version>-macos-universal.dmg` (the app, drag to Applications, plus the CLI binary)
- `tonepush-v<version>-macos-universal.tar.gz` (bare universal binaries, for Homebrew and scripts)
- `tonepush-v<version>-x86_64-pc-windows-msvc.zip`
- `tonepush-v<version>-aarch64-pc-windows-msvc.zip`
- `tonepush-v<version>-x86_64-pc-windows-msvc.msi`
- `tonepush-v<version>-aarch64-pc-windows-msvc.msi`
- `tonepush_<version>_amd64.deb`, `tonepush_<version>_arm64.deb`,
  `tonepush-<version>-1.x86_64.rpm`, `tonepush-<version>-1.aarch64.rpm`,
  `tonepush-<version>-x86_64.AppImage`, `tonepush-<version>-aarch64.AppImage`
- `tonepush-<version>-x86_64.flatpak`, `tonepush-<version>-aarch64.flatpak`
  (single-file Flatpak bundles of the same binaries, below; stable releases
  only)
- `tonepush-v<version>-vendor.tar.xz`
- `checksums.txt`
- `checksums.txt.sig` (an Ed25519 signature over `checksums.txt`, made with the
  key whose public half is `assets/update-public-key.hex`)

After packaging attaches the AppImages, the release workflow's
`sign-appimages` job verifies `checksums.txt` and every file it lists, adds
the AppImages to it and signs it again, so an AppImage can update itself. A
release whose AppImages aren't in the signed `checksums.txt` still works: the
AppImage says the release is out and points to its page.
- GitHub's automatic source archive for the tag

The Linux binary archives contain:

- `tonepush`
- `tonepush-gui`
- `tonepush-portable.txt` (the self-update marker; do not install it)
- `README.md`
- `LICENSE`
- `packaging/applications/tonepush.desktop`
- `packaging/icons/tonepush.svg`
- `packaging/udev/70-line6-hx.rules`

## Dependencies

Runtime:

- glibc and libgcc are the only linked libraries; the CLI needs nothing else
- the GUI loads the display stack at runtime: libGL, libxkbcommon, and
  Wayland or X11 client libraries, all present on any desktop install
- model names, parameter ranges, and artwork come from HX Edit's own data
  files, which are Line 6's and are not redistributable. The app walks the
  user through extracting them on first launch; packages must not bundle
  them.
- reading an HX Edit installer in-app needs 7-Zip (`7z`, `7za`, or `7zz` on
  PATH, or an ordinary Windows install of 7-Zip, which the app finds where
  the installer left it): package it as an optional dependency on Linux
  (`p7zip`) and Windows. macOS needs nothing extra; it uses hdiutil and pkgutil. A machine
  with HX Edit already installed needs no extraction at all: the app copies
  from the installation by itself.

Build time:

- Rust `1.98` or newer for the editor, `1.87` for the command-line tool and
  libraries (the pinned toolchain in `rust-toolchain.toml` is what CI uses; any
  newer stable works)
- on Linux, the GUI needs the usual egui build packages: `libxkbcommon-dev`,
  `libwayland-dev`, `libgl1-mesa-dev` or your distro's equivalents

## Build From Source

```sh
cargo build --release --locked
```

The two binaries land in `target/release/tonepush` and
`target/release/tonepush-gui`. `cargo test --workspace --locked` needs no
hardware; tests that do talk to a device are `#[ignore]`d by default.

For offline builds, unpack the vendor archive and build against it:

```sh
tar -xf tonepush-v<version>-vendor.tar.xz
cp -r tonepush-v<version>-vendor/.cargo .
cp tonepush-v<version>-vendor/Cargo.lock .
ln -s tonepush-v<version>-vendor/vendor vendor
cargo build --release --offline
```

The archive's `.cargo/config.toml` redirects crates.io to the vendored
sources; it is the file `cargo vendor` printed at archive time.

## Installed Files

Recommended installed files:

```text
/usr/bin/tonepush
/usr/bin/tonepush-gui
/usr/share/applications/tonepush.desktop
/usr/share/icons/hicolor/scalable/apps/tonepush.svg
/usr/lib/udev/rules.d/70-line6-hx.rules
/usr/share/licenses/tonepush/LICENSE
/usr/share/doc/tonepush/README.md
```

The udev rule is what lets a normal user open the USB device; without it every
connection fails with a permission error that looks like an application bug.
Do not force a udev reload from package scripts beyond the packaging norm for
your distro; tell the user to replug the device after installing.

## Updates

The editor checks `api.github.com` for a newer release once a day and says so
in its status bar. The macOS app from the DMG and the editor unpacked from a
Linux or Windows archive replace themselves after the user asks: the download
is verified against `checksums.txt.sig` and the key compiled into the app, and
if the new version does not start the previous one is restored. On macOS the
DMG's bundle must also have the identifier `rocks.tonepush.editor`, the
release's version and the running app's signing team.

A portable copy is recognised by `tonepush-portable.txt`, holding
`tonepush-portable-v1`, next to `tonepush-gui`. The release workflow adds it to
the Linux and Windows archives. The updater installs only `tonepush-gui` from
the new archive, and only a running `tonepush-gui` replaces itself; the
`tonepush` command-line tool beside it is never touched. Package contents must
not include the marker. The editor answers `--version` with
`tonepush <version>`; the updater asks the downloaded editor
before installing it, so that answer must not change.

Package-managed copies never replace themselves. The updater recognises
Homebrew (cask and formula), pacman and the AUR, dpkg, rpm, Flatpak, Snap, Nix
and `cargo install`, and anything else under `/usr`, and tells the user which
tool updates it. Packages need no patch to turn updates off.

## Package Status

Configured packaging destinations (publication is a separate step):

| Channel | Status | Notes |
|---|---|---|
| Arch AUR | Configured | `tonepush`, `tonepush-bin` and `tonepush-git` templates live in `packaging/arch/`. |
| Homebrew | Configured | The `tonepush` cask (the app, from the DMG) and the `tonepush` formula (the universal binaries) in `crmne/homebrew-tap`; templates live in `packaging/homebrew/`. |
| Plenty package repository | Configured | Signed apt, dnf, zypper and pacman repositories at pkgs.plenty.is, which `docs/install` adds. Published while `PUBLISH_HOSTED` is true: stable releases to the stable and beta channels, prereleases to the beta one alone ([Prereleases](#prereleases)). |
| Flatpak bundle | Configured | `rocks.tonepush.TonePush`, a release asset built by native-packages (below). |
| Flathub | Planned, by hand | The maintainer writes and submits the manifest by hand: Flathub's policy forbids AI-generated or AI-assisted submissions. |
| winget | Configured | `crmne.TonePush` in microsoft/winget-pkgs, from the manifests in `packaging/winget/` (below). |
| Nixpkgs | Not started | |
| Alpine aports | Not started | |
| Debian and Ubuntu | Configured | nFPM DEB files attached after release packaging succeeds. |
| RPM downloads | Configured | nFPM RPM files attached after release packaging succeeds. |
| openSUSE OBS | Not started | |

Edit recipes in this repository, then stage the generated files into their
downstream repositories. Upstream distribution acceptance remains separate from
building downloadable packages.

## Flatpak

native-packages turns each Linux target's package contents into a Flatpak
bundle, `tonepush-<version>-<arch>.flatpak`, from the `flatpak` section of
`native-packages.yaml`: the same binaries on `org.freedesktop.Platform` 26.08,
with no flatpak-builder or rebuild. The metainfo is
`packaging/flatpak/rocks.tonepush.TonePush.metainfo.xml`; add each release to
its `<releases>` when tagging. The sandbox reaches Wayland (X11 as the
fallback), the network, and every device (`--device=all`), which is the only
grant that reaches both the HX pedals' raw USB and the StompStation PRO's serial
port. Files go through the file chooser portal. A Flatpak cannot install the
udev rule, and the sandbox cannot see the host's, so the connect page tells
Flatpak users to add it by hand rather than reporting it missing.

## winget

`packaging/winget/` holds the manifests for the `crmne.TonePush` package in
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs). They install
the per-user MSI of each stable release; its fixed UpgradeCode tells winget
which installed program is TonePush. Submission is a manual step for the
maintainer, after the release's assets and `checksums.txt` exist. Write the
manifests from the published release, then validate, test and submit them from
a fork of winget-pkgs:

```sh
python3 packaging/winget/manifests.py vX.Y.Z /path/to/winget-pkgs
winget validate --manifest /path/to/winget-pkgs/manifests/c/crmne/TonePush/X.Y.Z
winget install --manifest /path/to/winget-pkgs/manifests/c/crmne/TonePush/X.Y.Z
```

Commit only that version's directory and open a pull request to
`microsoft/winget-pkgs` (or use `wingetcreate submit` on the directory).

## Smoke Tests

After packaging, run:

```sh
tonepush --version
tonepush --help
tonepush models >/dev/null && echo "catalog ok"   # only with HX Edit resources extracted
test -f /usr/share/applications/tonepush.desktop
test -f /usr/share/icons/hicolor/scalable/apps/tonepush.svg
test -f /usr/lib/udev/rules.d/70-line6-hx.rules
```

With an HX device on USB and HX Edit closed, also verify:

```sh
tonepush list
tonepush chain
```

## Automatic macOS notarization

The macOS release job builds the app first, then builds the `macos-universal`
target of `native-packages.yaml` with `--defer-recipes`, which runs
`packaging/macos/dmg.rb` and leaves the Homebrew and AUR recipes to the Linux
packaging job that runs once every asset is published.
The shared gem signs its owned input copy, notarizes the DMG, staples and validates
Apple's ticket, and only then records final checksums. Configure these repository
secrets, which the job exposes as environment variables:

- `APPLE_CERTIFICATE_P12`: base64 PKCS#12 Developer ID Application certificate and private key.
- `APPLE_CERTIFICATE_PASSWORD`: the export password.
- `APPLE_SIGNING_IDENTITY`: exact `Developer ID Application: Name (TEAMID)` identity.
- `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`: Apple email, Team ID and app-specific password.

A complete set enables notarization automatically. An incomplete set fails;
no values retain local builds without Developer ID signing. Application inputs
and the user's normal keychains remain unchanged. See the shared
[Apple setup and phase contract](https://github.com/crmne/native-packages/blob/v0.11.0/docs/apple-notarization.md).

After preparing `dist/macos-input` on a Mac, test packaging without publishing:

```sh
native-packages build --version 1.2.3 --target macos-universal \
  --defer-recipes --output dist/macos-packages-test
```

Secret configuration applies to future builds. Existing published DMGs retain
their original signatures; this setup does not replace release assets.

The universal portable tarball also runs through `native-packages notarize-macos`
before archiving. The shared command signs and submits the exact executable and
dylib tree in a temporary ZIP; only its returned signed copy enters the tarball.
Raw executables use Gatekeeper's online ticket lookup because they cannot carry
a stapled ticket. Both the CLI and GUI binary remain in the portable archive.

## Windows installer

Windows releases ship the portable zip and a per-user Windows Installer
package, built by native-packages from `packaging/windows/tonepush.wxs`
(`packaging/windows/msi.rb`). 0.9.0 to 0.10.0 also shipped an Inno Setup
program (`-setup.exe`); it is gone, because the package is the one signed and
tested.

The package takes over a copy the Inno Setup program installed: it installs
into that folder, removes Inno's uninstaller and its Settings > Apps entry,
and keeps the desktop shortcut. Settings and the library live outside the
program folder and stay. 0.9.1 and later update to the package by themselves
(the updater prefers the `.msi`). 0.9.0 looks for a `-setup.exe` that new
releases no longer have, so it stops finding updates; its users run the
`.msi` once (`docs/_guide/download.md` says so).

Both programs link the MSVC runtime statically (`.cargo/config.toml`), on x64
and arm64, so the zip and the package need no Visual C++ redistributable and
the winget manifests declare no dependency. CI and the release workflow fail if
an executable imports the runtime (`packaging/windows/check-runtime.ps1`).
`packaging/windows/tonepush.iss` stays only so `test-installer.ps1` can make
an Inno install for the package to take over.

## Windows signing

Tag releases sign `tonepush.exe`, `tonepush-gui.exe` and the MSI with Azure
Artifact Signing, as **PlentyLabs UG (haftungsbeschränkt) & Co. KG**, through
native-packages: `windows.signing` in `native-packages.yaml` turns it on,
`native-packages sign-windows` signs both executables before the zip and the
MSI pack them, and `native-packages build` signs the MSI before recording its
checksum. Each signature is SHA-256 Authenticode with Microsoft's RFC 3161
timestamp, checked to be `Valid` and PlentyLabs' before anything is attested
or uploaded (see native-packages'
[Windows code signing](https://github.com/crmne/native-packages/blob/v0.11.0/docs/_guides/windows-signing.md)).
The account, `plentylabs` in West Europe, is shared by Carmine's Windows apps
and managed in `crmne/terraform` (`azure/signing.tf`, its README's "Code
signing").

No secret is involved. The Windows build jobs run in this repository's
`windows-signing` environment, which deploys only from `v*` tags, and sign in
through GitHub's OIDC token as the Entra app `GitHub tonepush Windows signing`.
That app trusts only `repo:crmne@106617/tonepush@1323914608:environment:windows-signing` (GitHub's immutable subject, with the owner's and repository's ids) and holds
the "Artifact Signing Certificate Profile Signer" role on the account. The
environment's variables, none of them secret, are `AZURE_CLIENT_ID`,
`AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `AZURE_SIGNING_ENDPOINT`,
`AZURE_SIGNING_ACCOUNT` and `AZURE_SIGNING_PROFILE`.

`AZURE_SIGNING_PROFILE` names the Public Trust certificate profile
`plentylabs`, created once PlentyLabs' identity validation completed
(2026-10-26), so every tag release signs. Without the environment's signing
variables releases build unsigned; with only some of them, the Windows build
fails rather than ship unsigned.

A signature doesn't silence SmartScreen at once: reputation builds as people
download releases signed by the same publisher, so keep signing every release
with this identity.
