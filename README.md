# ecampus-scraper

A Rust tool for scraping data from [eCampus](https://ecampus.uni-bonn.de), the ILIAS learning management system of the University of Bonn. It provides functionality for session management, configuration of courses, and downloading course materials.

Forked from [FelixSmtt/iliasScraper](https://github.com/FelixSmtt/iliasScraper), which targets the ILIAS instance of KIT.

## Features

- Session management with support for Shibboleth authentication via the Uni Bonn Uni-ID
- JSON-based configuration for courses via CLI
- Downloading course materials with progress indication
- Syncing course materials to a local directory

## Installation

### Build from source

1. Clone the repository:

```bash
git clone https://github.com/paulmiro/ecampus-scraper.git
cd ecampus-scraper
```

2. Build and run the project using Cargo:

```bash
cargo run -r -- [COMMAND]
```

## Usage

```
Usage: ecampus-scraper [OPTIONS] [COMMAND]

Commands:
  tree    Fetch a course tree
  sync    Sync courses to local storage
  cli     Start interactive command line interface
  config  Show or edit configuration
  help    Print this message or the help of the given subcommand(s)

Options:
      --config <FILE>  Path to config.toml (credentials.toml and session.toml are stored next to it)
  -h, --help           Print help
  -V, --version        Print version
```

## Configuration

The configuration is stored in a TOML file located at `~/.config/ecampus-scraper/config.toml`. You can edit this file directly or use the CLI to manage your courses and settings.

```toml
path = "<path_to_download_directory>"

[[courses]]
name = "<course_name>" # Directory and display name for the course
id = 1234567           # ILIAS ref_id of the course or folder (the number in its URL)
```

On the first run you are asked for your Uni-ID and password. They are stored in plain text in `credentials.toml` next to the config file, and the login session is cached in `session.toml`.

## Nix Integration

This repository provides a nix Flake. You can use it either as a standard package or via the provided Home Manager module to manage your configuration declaratively.

### 1. Using the Home Manager Module (Recommended)

This is the cleanest way to use ecampus-scraper. It handles both the package installation and the creation of `~/.config/ecampus-scraper/config.toml`.

In your `flake.nix`:

```nix
{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    home-manager = {
      url = "github:nix-community/home-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    ecampus-scraper = {
      url = "github:paulmiro/ecampus-scraper";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, home-manager, ecampus-scraper, ... }: {
    # In your Home Manager configuration:
    homeConfigurations."user" = home-manager.lib.homeManagerConfiguration {
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      modules = [
        ecampus-scraper.homeManagerModules.default
        {
          programs.ecampus-scraper = {
            enable = true;
            settings = {
              path = "/home/user/Documents/University";
              courses = [
                { name = "Linear Algebra"; id = 1234567; }
                { name = "Computer Science 1"; id = 7654321; }
              ];
            };
          };
        }
      ];
    };
  };
}
```

### 2. Adding to System Packages

If you just want the binary without Nix-managed configuration:

```nix
{
  description = "My system configuration";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/release-25.11";
    ecampus-scraper = {
      url = "github:paulmiro/ecampus-scraper";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, ecampus-scraper, ... }: {
    nixosConfigurations.your-hostname = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ./configuration.nix
        ({ pkgs, ... }: {
          environment.systemPackages = [
            ecampus-scraper.packages.${pkgs.stdenv.hostPlatform.system}.default
          ];
        })
      ];
    };
  };
}
```

## License

This project is licensed under the MIT License. See the [LICENSE](LICENSE) file for details.
