# Written by `lnix init --project`: the development shell of lightnix.toml,
# for nix-shell and direnv (`use nix`). `lnix develop` enters it too.
{
  nixpkgs ? null,
  # An imported nixpkgs, e.g. `devShells.<system>.default = import ./shell.nix { inherit pkgs; };`
  pkgs ? null,
}:
import ./.lightnix {
  toml = ./lightnix.toml;
  lock = if builtins.pathExists ./lnix.lock then ./lnix.lock else null;
  inherit nixpkgs pkgs;
}
