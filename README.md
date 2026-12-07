# ecampus-scraper

A Rust tool for scraping data from [eCampus](https://ecampus.uni-bonn.de), the ILIAS learning management system of the University of Bonn. It provides functionality for session management, configuration of courses, and downloading course materials.

Forked from [FelixSmtt/iliasScraper](https://github.com/FelixSmtt/iliasScraper), which targets the ILIAS instance of KIT.

## Features

- Login via Shibboleth with the Uni Bonn Uni-ID, with the session cached between runs
- One-off downloads of a course into any directory
- TOML-based configuration of courses, editable via the CLI
- Syncing new course materials of all configured courses, and updating files that were replaced on eCampus
- Saving the descriptions of courses and folders as `course.md`, with their images in `.assets/`, and keeping them up to date
- Saving forum threads as markdown, one file per thread, updated when new posts are added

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
Usage: ecampus-scraper [OPTIONS] <COMMAND>

Commands:
  login     Log in and store the session and credentials in the config directory
  download  Download a course once, without it being configured
  tree      Print the tree of the configured courses
  sync      Download new and changed files of the configured courses
  config    Show or edit configuration
  help      Print this message or the help of the given subcommand(s)

Options:
      --config <FILE>  Path to config.toml (credentials.toml and session.toml are stored next to it)
  -h, --help           Print help
  -V, --version        Print version
```

## Configuration

The configuration is stored in a TOML file located at `~/.config/ecampus-scraper/config.toml`. You can edit this file directly or use the CLI to manage your courses and settings.

```toml
[[courses]]
name = "Linear Algebra"              # shown in output; can be used instead of the ID in commands
id = 1234567                         # ID of the course or folder, or its URL (see below)
path = "~/University/Linear Algebra" # the course's contents are downloaded directly into this directory
```

Instead of the ID, the URL of the course can be given, e.g. `https://ecampus.uni-bonn.de/ilias.php?baseClass=ilrepositorygui&ref_id=1234567`; this also works for all commands. The `path` of a course must be absolute or start with `~/`. Courses can also be added with `ecampus-scraper config course add <NAME> <ID> <PATH>` or `ecampus-scraper download <ID> <PATH> --save`. Commands that refer to a configured course, like `sync --course` or `config course rename`, also accept its name (case-insensitive), e.g. `ecampus-scraper sync --course "linear algebra"`.

### Updated files

When a file is replaced on eCampus, `sync` downloads its new version, as long as the local copy was not changed since its download. Files that may have been changed locally, including all files downloaded by older versions of ecampus-scraper, are listed at the end of the sync instead: delete them to get the new version, or use `sync --force` to overwrite all of them. `sync --redownload` downloads everything again. To know which files were changed, a `.cache.toml` is kept in the directory of each course.

### Credentials

`ecampus-scraper login` logs in and stores the session in `session.toml` and your Uni-ID and password in plain text in `credentials.toml`, both next to the config file and only readable by you. Afterwards, the other commands reuse the session and log in again with the stored credentials when it expires.

When a new login is needed, the Uni-ID and password are taken from the `ECAMPUS_USERNAME` and `ECAMPUS_PASSWORD` environment variables if both are set, otherwise from `credentials.toml`, and otherwise asked for interactively. Only `login` stores them.

## Nix Integration

This repository provides a nix Flake. You can use it either as a standard package or via the provided Home Manager module to manage your configuration declaratively.

### 1. Using the Home Manager Module (Recommended)

This is the cleanest way to use ecampus-scraper. It handles both the package installation and the creation of `~/.config/ecampus-scraper/config.toml`. The generated config is read-only, so manage courses in your Home Manager configuration instead of with `config course`. If `settings` is not set, no config is generated, and `config course` can be used as usual.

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
              courses = [
                { name = "Linear Algebra"; id = 1234567; path = "~/University/Linear Algebra"; }
                { name = "Computer Science 1"; id = 7654321; path = "~/University/CS 1"; }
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
