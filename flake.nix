# Written by `lnix init --project`: the development shell of lightnix.toml
# for `nix develop` and direnv (`use flake`); `lnix develop` enters it too.
# nixpkgs is locked in flake.lock, which `lnix update` moves. The rest of
# this file is yours: add outputs as you like.
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs, ... }:
    let
      forAllSystems = nixpkgs.lib.genAttrs nixpkgs.lib.systems.flakeExposed;
    in
    {
      # The `typed-music` command line, for `nix build`, `nix run` and
      # `lnix install github:bea4dev/TypedMusic`.
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          manifest = builtins.fromTOML (builtins.readFile ./src/typed-music/Cargo.toml);
        in
        rec {
          typed-music = pkgs.rustPlatform.buildRustPackage {
            pname = "typed-music";
            inherit (manifest.package) version;
            src = self;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [
              "-p"
              "typed-music"
            ];
            # The workspace's tests run with `cargo test`; some need git and the network.
            doCheck = false;
            nativeBuildInputs = [ pkgs.makeWrapper ];
            # Packages are fetched with git, and live sound loads ALSA at run time.
            postInstall = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              wrapProgram $out/bin/typed-music \
                --suffix PATH : ${pkgs.lib.makeBinPath [ pkgs.git ]} \
                --suffix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath [ pkgs.alsa-lib ]}
            '';
            meta = {
              inherit (manifest.package) description;
              mainProgram = "typed-music";
            };
          };
          default = typed-music;
        }
      );

      devShells = forAllSystems (system: {
        default = import ./.lightnix {
          toml = ./lightnix.toml;
          lock = if builtins.pathExists ./lnix.lock then ./lnix.lock else null;
          pkgs = nixpkgs.legacyPackages.${system};
        };
      });
    };
}
