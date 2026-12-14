# ecampus-scraper

[English](README.md) | Deutsch

Ein Tool zum Herunterladen von Kursinhalten aus [eCampus](https://ecampus.uni-bonn.de), dem ILIAS der Universität Bonn.

Ein Fork von [FelixSmtt/iliasScraper](https://github.com/FelixSmtt/iliasScraper), das für die ILIAS-Instanz des KIT entwickelt wurde.

## Funktionen

Dieses Tool kann eine Reihe an verschiedenen Kursdaten herunterladen:
- Kursinhalte (Beschreibungen, eingebettete Bilder)
- Dateien und Ordner (Folien, Übungsblätter, Vorlesungsskripte, Videos, etc.)
- Inhalte verknüpfter Gruppen (nur, wenn du ihnen beigetreten bist)
- Foren
- OpenCast-Videos
- Tests (nur, wenn du sie mindestens einmal abgeschlossen hast)

(Noch) nicht unterstützt:
- Dateien aus anderen Quellen (z. B. Sciebo)
- Sorten von inhalten die ich in meinen Kursen bis jetzt noch nicht gefunden habe. Öffne gerne einen Issue oder eine Pull Request falls du hier Etwas gefunden hast.

## Installation

### Aus dem Quellcode bauen

1. Klone das Repository:

```sh
git clone https://github.com/paulmiro/ecampus-scraper.git
cd ecampus-scraper
```

2. Baue und starte das Projekt mit Cargo:

```sh
cargo run -r -- [COMMAND]
```

### Mit Nix ausführen

```sh
nix run github:paulmiro/ecampus-scraper -- [COMMAND]
```

## Verwendung

```sh
ecampus-scraper login    # fragt nach Uni-ID und Passwort und speichert die Zugangsdaten auf deinem Gerät
ecampus-scraper download 1234567 "~/University/Linear Algebra"    # Kursinhalte einmal herunterladen
ecampus-scraper download 1234567 "~/University/Linear Algebra" --no-videos    # wie oben, aber ohne Videos
ecampus-scraper config course add 1234567 "~/University/Linear Algebra"    # einen Kurs zur Konfiguration hinzufügen
ecampus-scraper sync    # alle Kurse aus der Konfiguration aktualisieren
ecampus-scraper sync 1234567    # nur einen Kurs aktualisieren
```

## Konfiguration

Die Konfiguration liegt in einer TOML-Datei unter `~/.config/ecampus-scraper/config.toml`.  
Du kannst diese Datei direkt bearbeiten oder deine Kurse und Einstellungen über die CLI verwalten.

```toml
[[courses]]
name = "Linear Algebra"    # Anzeigename
id = 1234567    # ID des Kurses oder Ordners, oder seine URL
path = "~/University/Linear Algebra"    # Pfad, in den heruntergeladen wird
videos = true    # auf false setzen, um keine Videos herunterzuladen
```

### Aktualisieren von Dateien

Jeder heruntergeladene Kurs enthält eine `.cache.toml`-Datei, in der gespeichert wird, wann jede Datei zuletzt auf eCampus geändert wurde. Der Befehl `sync` aktualisiert Dateien nur, wenn sich dieses Datum ändert.  
Mit `ecampus-scraper sync --redownload` kannst du alle Dateien erneut herunterladen.

### Zugangsdaten

`ecampus-scraper login` meldet dich an und speichert deine Uni-ID und dein Passwort im Klartext in `~/.config/ecampus-scraper/credentials.toml`, sowie die Sitzung in `~/.config/ecampus-scraper/session.toml`.  
Dieser befehl ist nicht zwingend notwändig. Du kannst ihn überspringen, damit deine Zugangsdaten nicht gespeichert werden, musst dann aber deine Uni-ID und dein Passwort jedes Mal neu eingeben, wenn die gespeicherte Sitzung abläuft.

## Nix-Integration

Dieses Repository stellt einen Nix-Flake bereit. Du kannst ihn entweder als normales Paket verwenden oder über das mitgelieferte Home-Manager-Modul deine Konfiguration deklarativ verwalten.

## Lizenz

Dieses Projekt steht unter der MIT-Lizenz. Details findest du in der Datei [LICENSE](LICENSE).
