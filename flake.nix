{
  description = "eCampus Scraper Tool";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-parts = {
      url = "github:hercules-ci/flake-parts";
      inputs.nixpkgs-lib.follows = "nixpkgs";
    };
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } (
      { self, ... }:
      {
        systems = [
          "x86_64-linux"
          "aarch64-linux"
          "x86_64-darwin"
          "aarch64-darwin"
        ];

        perSystem =
          { pkgs, system, ... }:
          let
            rustToolchain = pkgs.rust-bin.stable.latest.default.override {
              extensions = [
                "rust-src"
                "rust-analyzer"
              ];
            };
          in
          {
            _module.args.pkgs = import inputs.nixpkgs {
              inherit system;
              overlays = [ (import inputs.rust-overlay) ];
            };

            packages.default = pkgs.rustPlatform.buildRustPackage {
              pname = "ecampus-scraper";
              version = (pkgs.lib.importTOML ./Cargo.toml).package.version;
              src = ./.;

              cargoLock.lockFile = ./Cargo.lock;

              # nixpkgs makes aws-lc-sys (the rustls crypto backend) link against a system aws-lc
              nativeBuildInputs = [ pkgs.pkg-config ];
              buildInputs = [ pkgs.aws-lc ];

              meta = {
                description = "eCampus Scraper Tool";
                homepage = "https://github.com/paulmiro/ecampus-scraper";
                license = pkgs.lib.licenses.mit;
                mainProgram = "ecampus-scraper";
              };
            };

            devShells.default = pkgs.mkShell {
              packages = [ rustToolchain ];
              RUST_SRC_PATH = "${rustToolchain}/lib/rustlib/src/rust/library";
            };
          };

        flake.homeManagerModules.default =
          {
            config,
            options,
            lib,
            pkgs,
            ...
          }:
          let
            cfg = config.programs.ecampus-scraper;
          in
          {
            options.programs.ecampus-scraper = {
              enable = lib.mkEnableOption "eCampus Scraper Tool";

              settings = lib.mkOption {
                type = lib.types.submodule {
                  options = {
                    courses = lib.mkOption {
                      type = lib.types.listOf (
                        lib.types.submodule {
                          options = {
                            name = lib.mkOption {
                              type = lib.types.nullOr lib.types.str;
                              default = null;
                              description = "Name of the course, shown in output and usable instead of the ID in commands";
                            };
                            id = lib.mkOption {
                              type = lib.types.either lib.types.ints.unsigned lib.types.str;
                              description = "ID or URL of the course or folder";
                            };
                            path = lib.mkOption {
                              type = lib.types.str;
                              description = "Directory to download the course's contents into; absolute or starting with ~/";
                            };
                            videos = lib.mkOption {
                              type = lib.types.bool;
                              default = true;
                              description = "Download the course's videos; --no-videos skips them for all courses";
                            };
                          };
                        }
                      );
                      default = [ ];
                      description = "List of courses to scrape";
                    };
                  };
                };
                description = ''
                  Configuration written to config.toml. If it is not set, no config.toml is
                  generated, and courses can be managed with `ecampus-scraper config course`.
                '';
              };
            };

            config = lib.mkIf cfg.enable {
              home.packages = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];

              xdg.configFile."ecampus-scraper/config.toml" =
                lib.mkIf options.programs.ecampus-scraper.settings.isDefined
                  {
                    source = (pkgs.formats.toml { }).generate "config.toml" (
                      cfg.settings
                      // {
                        courses = map (lib.filterAttrs (_: value: value != null)) cfg.settings.courses;
                      }
                    );
                  };
            };
          };
      }
    );
}
