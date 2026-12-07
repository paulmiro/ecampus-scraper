{
  description = "eCampus Scraper Tool";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    utils.url = "github:numtide/flake-utils";
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      utils,
    }:
    let
      hmModule =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.ecampus;
        in
        {
          options.programs.ecampus = {
            enable = lib.mkEnableOption "eCampus Scraper Tool";

            settings = lib.mkOption {
              type = lib.types.submodule {
                options = {
                  path = lib.mkOption {
                    type = lib.types.str;
                    description = "Path to download directory";
                  };
                  courses = lib.mkOption {
                    type = lib.types.listOf (
                      lib.types.submodule {
                        options = {
                          name = lib.mkOption { type = lib.types.str; };
                          id = lib.mkOption { type = lib.types.ints.unsigned; };
                        };
                      }
                    );
                    default = [ ];
                    description = "List of courses to scrape";
                  };
                };
              };
              description = "Configuration for config.json";
            };
          };

          config = lib.mkIf cfg.enable {
            home.packages = [ self.packages.${pkgs.system}.default ];

            xdg.configFile."ecampus/config.json".text = builtins.toJSON cfg.settings;
          };
        };
    in
    (utils.lib.eachDefaultSystem (
      system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };

        rustToolchain = pkgs.rust-bin.stable.latest.default.override {
          extensions = [
            "rust-src"
            "rust-analyzer"
          ];
        };

        ecampus-pkg = pkgs.rustPlatform.buildRustPackage {
          pname = "ecampus";
          version = "2.3.0";
          src = ./.;
          meta = with pkgs.lib; {
            description = "eCampus Scraper Tool";
            homepage = "https://github.com/paulmiro/ecampus-scraper";
            license = licenses.mit;
          };

          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = with pkgs; [
            pkg-config
            rustToolchain
          ];

          buildInputs = with pkgs; [
            openssl
          ];

          PKG_CONFIG_PATH = "${pkgs.openssl.dev}/lib/pkgconfig";
        };

        ecampus-desktop = pkgs.makeDesktopItem {
          name = "ecampus";
          exec = "ecampus";
          icon = "ecampus-icon";
          comment = "eCampus Scraper Tool";
          desktopName = "eCampus Scraper";
          categories = [
            "Utility"
            "Network"
          ];
          terminal = true;
        };

      in
      {
        packages.default = pkgs.symlinkJoin {
          name = "ecampus-full";
          paths = [
            ecampus-pkg
            ecampus-desktop
          ];
          postBuild = ''
            mkdir -p $out/share/icons/hicolor/256x256/apps
            mkdir -p $out/share/pixmaps

            cp ${./assets/icon.png} $out/share/icons/hicolor/256x256/apps/ecampus-icon.png
            cp $out/share/icons/hicolor/256x256/apps/ecampus-icon.png $out/share/pixmaps/ecampus-icon.png
          '';
        };

        devShells.default = pkgs.mkShell {
          buildInputs = [
            rustToolchain
            pkgs.openssl
            pkgs.pkg-config
          ];
          RUST_SRC_PATH = "${rustToolchain}/lib/rustlib/src/rust/library";
        };
      }
    ))
    // {
      homeManagerModules.default = hmModule;
    };
}
