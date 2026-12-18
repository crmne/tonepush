{
  description = "Editor and tone library for Line 6 HX pedals and the StompStation PRO";

  inputs = {
    # Keep the lock current. On Linux the window draws through the system's
    # graphics driver, which loads only into a program built with the same or
    # a newer glibc, so a lock older than the user's NixOS fails to open a
    # window (crmne/spotifast#904).
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    # rust-toolchain.toml pins the compiler so local builds and CI agree.
    # This reads that file rather than restating the version here.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      ...
    }:
    let
      systems = [
        "aarch64-linux"
        "x86_64-linux"
        # Nixpkgs unstable no longer supports x86_64-darwin.
        "aarch64-darwin"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ (import rust-overlay) ];
            }
          )
        );
      # The editor dlopens its Wayland, X11 and GL libraries at run time; it
      # links nothing but glibc and libgcc.
      guiLibs =
        pkgs: with pkgs; [
          libxkbcommon
          wayland
          libGL
          libx11
          libxcursor
          libxi
          libxrandr
        ];
    in
    {
      devShells = forAllSystems (
        pkgs:
        let
          inherit (pkgs.stdenv.hostPlatform) isLinux;
        in
        {
          default = pkgs.mkShell (
            {
              packages = with pkgs; [
                (rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
                rust-analyzer
                pkg-config
                # Reads an HX Edit installer for its model data.
                p7zip
              ];
            }
            // pkgs.lib.optionalAttrs isLinux {
              LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (guiLibs pkgs);
            }
          );
        }
      );

      packages = forAllSystems (
        pkgs:
        let
          inherit (pkgs.stdenv.hostPlatform) isLinux isDarwin;
          toolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
          rustPlatform = pkgs.makeRustPlatform {
            cargo = toolchain;
            rustc = toolchain;
          };
          tonepush = rustPlatform.buildRustPackage rec {
            pname = "tonepush";
            version = (pkgs.lib.importTOML ./Cargo.toml).workspace.package.version;
            src = self;

            # Read straight from the lock file, so a dependency update needs
            # no vendor hash. Git dependencies (fastframe and the egui and
            # winit forks) are fetched by their pinned commit, which needs no
            # hash either.
            cargoLock = {
              lockFile = ./Cargo.lock;
              allowBuiltinFetchGit = true;
            };

            # The editor and the CLI by name. The whole workspace would drag in
            # the Ruby extension, which links against libruby and is nothing to
            # do with this package. The tests are the ones the AUR package
            # runs; those that need a pedal or a GPU are #[ignore]d.
            cargoBuildFlags = [
              "-p"
              "tonepush-cli"
              "-p"
              "tonepush-gui"
            ];
            cargoTestFlags = [
              "-p"
              "hx-proto"
              "-p"
              "hx-catalog"
              "-p"
              "tonepush-cli"
              "-p"
              "tonepush-gui"
            ];

            nativeBuildInputs =
              with pkgs;
              [
                pkg-config
                makeWrapper
              ]
              # Sandboxed stand-ins for iconutil and codesign in bundle.sh.
              ++ lib.optionals isDarwin [
                icnsify
                rcodesign
              ];
            # The updater's client is built with the platform's verifier, which
            # loads the system's CA certificates, and the build sandbox has
            # none; cacert's setup hook sets SSL_CERT_FILE for the tests.
            nativeCheckInputs = [ pkgs.cacert ];
            # The sandbox's temporary directory is the build directory, which
            # holds target/. hx-catalog checks that an installer unpacks beside
            # the model data rather than in the system's temporary directory,
            # so give the tests one of their own outside target/. The sandbox
            # has no time zone database either, which the editor's day labels
            # are tested against.
            preCheck = ''
              export TMPDIR="$NIX_BUILD_TOP/tmp"
              mkdir -p "$TMPDIR"
              export TZDIR=${pkgs.tzdata}/share/zoneinfo
            '';

            # Newer nixpkgs' cargoSetupHook (NixOS/nixpkgs#537108) sets
            # AWS_LC_SYS_USE_SYSTEM, which would make rustls's aws-lc-sys look
            # for a system AWS-LC instead of building its bundled copy, as
            # every other TonePush build does.
            dontCargoUseSystemLibs = true;

            postInstall =
              pkgs.lib.optionalString isLinux ''
                install -Dm644 packaging/applications/tonepush.desktop \
                  $out/share/applications/tonepush.desktop
                install -Dm644 packaging/icons/tonepush.svg \
                  $out/share/icons/hicolor/scalable/apps/tonepush.svg
                # NixOS installs it with services.udev.packages, so the pedal
                # opens without root.
                install -Dm644 packaging/udev/70-line6-hx.rules \
                  $out/lib/udev/rules.d/70-line6-hx.rules
              ''
              # Mirrors packaging/macos/bundle.sh: TonePush.app around the
              # editor, with the version stripped of any prerelease suffix.
              # bin/tonepush stays the command-line tool.
              + pkgs.lib.optionalString isDarwin ''
                app=$out/Applications/TonePush.app
                mkdir -p $app/Contents/MacOS $app/Contents/Resources
                mv $out/bin/tonepush-gui $app/Contents/MacOS/tonepush
                chmod 755 $app/Contents/MacOS/tonepush
                # The command runs the bundled executable, so macOS applies the
                # bundle's Info.plist.
                makeWrapper $app/Contents/MacOS/tonepush $out/bin/tonepush-gui
                sed "s/__VERSION__/''${version%%-*}/g" packaging/macos/Info.plist \
                  > $app/Contents/Info.plist
                icnsify packaging/macos/icon-1024.png \
                  --output $app/Contents/Resources/tonepush.icns
              '';

            postFixup =
              # Reading an HX Edit installer needs 7-Zip on Linux. It comes
              # after the user's own PATH, so a 7z already there is used first.
              pkgs.lib.optionalString isLinux ''
                wrapProgram $out/bin/tonepush-gui \
                  --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath (guiLibs pkgs)} \
                  --suffix PATH : ${pkgs.lib.makeBinPath [ pkgs.p7zip ]}
                wrapProgram $out/bin/tonepush \
                  --suffix PATH : ${pkgs.lib.makeBinPath [ pkgs.p7zip ]}
              ''
              # Sign after the strip hook, which would invalidate the signature.
              + pkgs.lib.optionalString isDarwin ''
                rcodesign sign $out/Applications/TonePush.app
              '';

            meta = {
              description = "Editor and tone library for Line 6 HX pedals and the StompStation PRO";
              homepage = "https://tonepush.rocks";
              license = pkgs.lib.licenses.mit;
              mainProgram = "tonepush-gui";
              # The flake publishes only aarch64-darwin. Older nixpkgs, for
              # example through follows, still list x86_64-darwin.
              platforms = pkgs.lib.platforms.linux ++ [ "aarch64-darwin" ];
            };
          };
        in
        {
          default = tonepush;
          inherit tonepush;
        }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt-tree);
    };
}
