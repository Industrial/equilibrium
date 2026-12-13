{
  description = "equilibrium: drive a network of repositories to dependency equilibrium";

  # Consumers set `inputs.nixpkgs.follows`, so this pin only matters for
  # building the repository on its own.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = {
    self,
    nixpkgs,
    ...
  }: let
    systems = ["x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin"];
    forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
  in {
    packages = forAllSystems (pkgs: let
      equilibrium = pkgs.rustPlatform.buildRustPackage {
        pname = "equilibrium";
        inherit ((builtins.fromTOML (builtins.readFile ./Cargo.toml)).package) version;
        src = pkgs.lib.fileset.toSource {
          root = ./.;
          fileset = pkgs.lib.fileset.unions [./Cargo.toml ./Cargo.lock ./build.rs ./src ./tests];
        };
        cargoLock.lockFile = ./Cargo.lock;
        # Tests run git and sh; git wants a writable HOME.
        nativeCheckInputs = [pkgs.git];
        preCheck = ''export HOME="$TMPDIR"'';
        # gh, git and curl are what equilibrium drives; they are found on the
        # user's PATH first, these only when the user has none.
        nativeBuildInputs = [pkgs.makeWrapper];
        postInstall = ''
          wrapProgram $out/bin/equilibrium --suffix PATH : ${pkgs.lib.makeBinPath [pkgs.gh pkgs.git pkgs.curl]}
        '';
        meta = {
          description = "Drive a network of repositories to dependency equilibrium";
          homepage = "https://github.com/Industrial/equilibrium";
          license = pkgs.lib.licenses.mit;
          mainProgram = "equilibrium";
        };
      };
    in {
      inherit equilibrium;
      default = equilibrium;
    });

    checks = forAllSystems (pkgs: {
      inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) equilibrium;
    });

    devShells = forAllSystems (pkgs: {
      default = pkgs.mkShell {
        packages = with pkgs; [cargo rustc clippy rustfmt rust-analyzer git gh];
      };
    });

    formatter = forAllSystems (pkgs: pkgs.alejandra);
  };
}
