# ecampus-scraper

English | [Deutsch](README.de.md)

A tool for downloading course data from [eCampus](https://ecampus.uni-bonn.de), the ILIAS learning management system of the University of Bonn.

Forked from [FelixSmtt/iliasScraper](https://github.com/FelixSmtt/iliasScraper), which targets the ILIAS instance of KIT.

## Features

This tool can download:
- Course Contents (descriptions, embedded images)
- Files and Folders (slides, exercise sheets, lecture notes, videos, etc.)
- Data from linked Groups (only if you have joined it)
- Forums
- OpenCast Videos
- Tests (only if you have finished it at least once)

Not (yet) supported:
- Files from linked sources (e.g. Sciebo)
- Types of contents that I haven't found in my own courses yet. Feel free to open an issue or pull request if you find something here. 

## Installation

### Build from source

1. Clone the repository:

```sh
git clone https://github.com/paulmiro/ecampus-scraper.git
cd ecampus-scraper
```

2. Build and run the project using Cargo:

```sh
cargo run -r -- [COMMAND]
```

### Run with Nix

```sh
nix run github:paulmiro/ecampus-scraper -- [COMMAND]
```

## Usage

```sh
ecampus-scraper login    # asks for uni-id and password, and saves the credentials to disk
ecampus-scraper download 1234567 "~/University/Linear Algebra"    # download course data once
ecampus-scraper download 1234567 "~/University/Linear Algebra" --no-videos    # same as above, but skip all videos
ecampus-scraper config course add 1234567 "~/University/Linear Algebra"    # add a course to the configuration
ecampus-scraper sync    # update all courses in the config
ecampus-scraper sync 1234567    # update only one course
```

## Configuration

The configuration is stored in a TOML file located at `~/.config/ecampus-scraper/config.toml`.  
You can edit this file directly or use the CLI to manage your courses and settings.

```toml
[[courses]]
name = "Linear Algebra"    # cosmetic name
id = 1234567    # ID of the course or folder, or its URL
path = "~/University/Linear Algebra"    # path to download into
videos = true    # set to false to skip downloading videos
```

### Updating Files

Each downloaded course contains a `.cache.toml` file to track the date each file was last changed on eCampus. The `sync` subcommand updates files only if this date changes.  
You can use `ecampus-scraper sync --redownload` re-download every file.

### Credentials

`ecampus-scraper login` logs in and stores your Uni-ID and password in plain text in `~/.config/ecampus-scraper/credentials.toml` and the session in `~/.config/ecampus-scraper/session.toml`.  
You can skip this command to avoid storing your credentials on disk, but you'll have to re-enter your Uni-ID and password every time the stored session expires.

## Nix Integration

This repository provides a nix Flake. You can use it either as a standard package, or via the provided Home Manager module to manage your configuration declaratively.

## License

This project is licensed under the MIT License. See the [LICENSE](LICENSE) file for details.
