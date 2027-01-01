<img src="assets/logo.svg" width="128" align="right" alt="">

# VPX Loader

[English](README.md)

Frontend für Visual Pinball X 10.9, aufgebaut wie das eingebaute Frontend, dazu **Playlists** und **Loading-Videos**.

![Tischauswahl, die Versionen eines Tisches und das Menü](assets/screenshots/loader_de.jpg)

## Start

Das Paket für Windows oder Linux von der [Release-Seite](https://github.com/mkl66/vpx_loader/releases) laden, in einen
eigenen Ordner entpacken und `vpx_loader` starten. Beim ersten Start übernimmt das Programm Tabellenordner, Theme, Sortierung,
Jukebox- und Toneinstellungen aus der `VPinballX.ini`. Fensterlagen und Tastenbelegung liest es bei jedem Start von
dort. Der VPX Loader selbst ändert die Datei nie. Im Cabinet-Modus sind die Bildschirme seiner Fenster um sie herum schwarz,
damit kein Desktop durchscheint, etwa unter dem Backglass.

Alle Pfade stehen unter *Menü › Optionen*, Enter öffnet jeweils die Dateiauswahl: `VPinballX.exe`, `VPinballX.ini`,
`ffmpeg.exe`, *Media-Ordner für Playlists* und *Tabellenordner hinzufügen*. Bei einer anderen INI-Datei gelten Fenster,
Tasten und Tongerät sofort, und VPX startet mit `-Ini <Datei>`. *Standard verwenden* stellt zurück.
Themes kommen aus `assets\frontend` neben VPX.

Zu jedem Tisch stehen **Version** und **Erschienen** auf der Hauptseite. Beides kommt aus der Tischdatei (Tischinfo
in VPX). Hat der Autor kein Erscheinungsdatum eingetragen, steht dort „unbekannt“ mit dem Speicherdatum.
Darunter stehen die eigenen **Playlists**, in denen der Tisch vorkommt.

Beides lässt sich unter *Menü › Tisch › Tabellen-Info* ändern. Der Loader schreibt es in die `.info` des Tisches (`Version`
und `ReleaseDate` im Abschnitt `Info`). Dort hat es Vorrang vor der Tischdatei, die selbst unverändert bleibt. Ein leerer
Eintrag zeigt wieder die Werte der Tischdatei.

Liegen mehrere Tische in einem Ordner, hat jeder seine eigene `<Tischdatei>.info`, und Änderungen gelten nur für diesen Tisch.
Fehlt die Datei, legt der Loader sie bei der ersten Änderung oder beim ersten Start an. VPX nähme sonst `<Ordner>.info` und
zählte die Spiele dort.

Passt ein Playfield-Video nicht zum Bildschirm, weil es für eine andere Auflösung aufgenommen wurde, hilft *Menü › Ansicht ›
Playfield-Darstellung*: *gestreckt* zeigt das ganze Bild und verzerrt es dafür, *ganz sichtbar* behält die Proportionen und
füllt den Rand unscharf, *füllend* schneidet ab, was übersteht. *wie Theme* überlässt es dem Theme.

Videos laufen mit bis zu 60 Bildern/s, unter Windows im Takt des Monitors. Liegen mehrere Dateien einer Art vor, gehen Videos vor Bildern
und `mp4` vor `f4v`/`flv`.

Für Videos und Ton wird [**ffmpeg**](https://ffmpeg.org/download.html) gebraucht (im PATH, neben dem Programm oder unter *Optionen* ausgewählt), ab Version 4.4.
Aufnahmen im Spiel brauchen unter Windows Version 8.1.

Eigene Daten liegen in `%APPDATA%\vpx_loader`, unter Linux in `~/.config/vpx_loader`: `config.json` und `playlists.json`.

### Linux

- Das Programm läuft über X11, unter Wayland über XWayland. Nur so kann es seine Fenster selbst anordnen und die linke von
  der rechten Umschalttaste unterscheiden.
- Gebraucht werden `ffmpeg` sowie ALSA und udev (`libasound2`, `libudev1`), die fast überall schon vorhanden sind.
- Die Einstellungen von VPX sucht es in `~/.local/share/VPinballX/10.9`, `VPinballX_BGFX` im PATH. Beides lässt sich unter
  *Menü › Optionen* ändern.
- Auch VPX wird über X11 gestartet (`SDL_VIDEO_DRIVER=x11,wayland`), denn unter Wayland sieht kein anderes Programm seine
  Fenster und Tasten: F10 und Aufnahmen gingen nicht. VPX hat dann kein HDR. Wer `SDL_VIDEO_DRIVER` selbst setzt, zum
  Beispiel auf `wayland`, dessen Wert gilt.

## Tasten

Eine eigene Tastaturbelegung in VPX kommt zu den festen Tasten hinzu.

| Taste | Wirkung |
|---|---|
| Umschalt links/rechts (Flipper), Pfeile | blättern; gedrückt halten wird schneller |
| Strg links/rechts (Magna) | zum nächsten Buchstaben, Jahr, Hersteller … je nach Sortierung |
| Enter | Tisch starten, Playlist öffnen oder zurück |
| **F10**, Leertaste, 1 (Start) | Menü |
| **P**, B (Extra Ball) | **Playlist auswählen** |
| **Bild auf/ab**, Pfeile quer zum Rad | **zur vorigen/nächsten Playlist** |
| F | Favorit an/aus |
| **M** | **Logo, Flyer und Hilfe** des Tisches anzeigen, auch unter *Menü › Tisch* |
| Esc | eine Ebene zurück, auf der obersten Ebene beenden |
| **F10** im Spiel | **Medien aufnehmen**, beendet eine laufende Aufnahme |

Maus, Touch und Gamepad gehen auch.

Das Menü und das Fenster zum Aufnehmen werden mit der Maus oder diesen Tasten bedient, dazu Enter, Leertaste und Esc:

| Taste im Menü | Wirkung |
|---|---|
| Umschalt links, Pfeil links | Wert verkleinern; auf der Registerleiste zum linken Register |
| Umschalt rechts, Pfeil rechts | Wert vergrößern; auf der Registerleiste zum rechten Register |
| Strg links, Pfeil hoch | eine Zeile nach oben |
| Strg rechts, Pfeil runter | eine Zeile nach unten |

Die Registerleiste liegt über der ersten Zeile.

### Logo, Flyer und Hilfe

M zeigt die zusätzlichen Bilder eines Tisches in voller Größe. Sie liegen wie alle Medien in seinem Ordner `medias`, mit der
Art vor dem Namen der Tischdatei: `(Logo)`, `(Flyer)`, `(GameHelp)` oder `(Help)`, `(GameInfo)` oder `(Info)`, zum Beispiel
`(Flyer) <Tischdatei>.png`. Weitere Seiten stehen hinter der Art: `(Flyer 2)`. Links/rechts blättert, Esc schließt.

### Eigene Namen für die Medien

Welcher Name in Klammern zu welchem Medientyp gehört, steht in der `config.json` unter `media_names`. So lassen sich
vorhandene Sammlungen nutzen, ohne die Dateien umzubenennen:

```json
"media_names": {
  "wheel": ["Wheel"],
  "scoreview": ["FullDMD", "ScoreView"]
}
```

Von mehreren Namen gilt der erste, zu dem eine Datei vorhanden ist. Eine Datei mit dem Namen des Tisches kommt aber immer vor
einer mit dem Namen des Ordners. Logo, Flyer, Hilfe und Info zeigen die Dateien aller ihrer Namen. Die Typen sind `wheel`,
`playfield`, `backglass`, `scoreview`, `topper`, `loading`, `audio`, `audiolaunch`, `logo`, `flyer`, `gamehelp` und `gameinfo`.
Fehlt ein Typ, gelten die üblichen Namen, und eine leere Liste schaltet ihn ab. Groß- und Kleinschreibung ist egal. Aufnahmen
bekommen den ersten Namen.

Die Datei nur bei beendetem Loader bearbeiten, denn er schreibt sie selbst neu. Kann er sie nicht lesen, etwa weil ein Komma
fehlt, startet er mit neuen Einstellungen und hebt die alte Datei als `config.defekt.json` auf.

## Mehrere Tische in einem Ordner

Liegen mehrere Versionen eines Tisches in einem Ordner, steht unter *Alle Tische* nur der **Haupttisch**, als Stapel mit der
Anzahl. Enter öffnet ein zweites Rad mit allen Versionen. Der Haupttisch ist vorgewählt, ein zweites Enter startet ihn.
Blättern wählt eine andere Version, Esc führt zurück.

Haupttisch ist der Tisch, der wie sein Ordner heißt. *Menü › Tisch › Haupttisch des Ordners* legt einen anderen fest. Gibt
es keinen, gilt der Ordner als Sammlung verschiedener Tische, und alle stehen einzeln da. In Favoriten, eigenen Playlists,
*Zuletzt gespielt* und *Meistgespielt* steht jede Version für sich. Ein Filter zeigt die Gruppe, sobald eine Version passt.
*Menü › Ansicht › Tische eines Ordners gruppieren* schaltet das Ganze ab.

## Playlists

- Die oberste Ebene hat drei Plätze: *Alle Tische*, *Playlists* und *Favoriten*. Unter *Playlists* stehen die eigenen
  Listen, danach *Zuletzt gespielt* und *Meistgespielt*.
- *Alle Tische* enthält immer jeden vorhandenen Tisch und lässt sich nicht ändern.
- Beim Start geht es bei dem Tisch und in der Liste weiter, wo das Programm zuletzt war.
- Eigene Listen bilden einen Baum: Jede Playlist kann Tische und Unterlisten enthalten.
- Im Rad stehen zuerst *Zurück*, dann die Unterlisten, dann die Tische.
- *Menü › Tisch › Zu Playlist hinzufügen* legt Listen an und nimmt den gewählten Tisch auf oder heraus.
- *Menü › Playlists* zeigt den Baum und ändert ihn direkt:

  | Bedienung | Wirkung auf die markierte Playlist |
  |---|---|
  | Doppelklick | Name ändern |
  | Bild auf/ab | Platz in ihrer Ebene |
  | Umschalt links, Pfeil links | eine Ebene nach oben, hinter die bisherige übergeordnete Liste |
  | Umschalt rechts, Pfeil rechts | eine Ebene nach unten, in die Liste darüber |
  | Einfg | neue Unterliste; auf einer festen Liste eine neue Playlist direkt unter *Playlists* |
  | Entf | löschen, zweimal drücken. Unterlisten rücken eine Ebene nach oben |
  | Enter | Playlist öffnen |
  | Leertaste, Rechtsklick | Medien zuordnen, Tische ordnen (Bild auf/ab) und entfernen |
- Der Filter unter *Ansicht* gilt überall, auch bei *Alle Tische*.
  Möglich sind Favoriten, Typ (Solid State, Elektromechanisch, Original), Tag, Hersteller und Jahrzehnt. Der Typ kommt aus
  der `.info` (*Type*). Steht „Original“ als Hersteller in der `.info` oder im Dateinamen, zählt der Tisch als Original. Fehlt der Eintrag, gilt: ab 1977
  Solid State, davor elektromechanisch.
- Die Liste merkt sich den Pfad relativ zum Tabellenordner. Fehlende Tische bleiben eingetragen.

### Medien für Playlists und Navigation

Sie liegen im Ordner `Frontend Media`, aufgebaut wie bei PinUP Popper. Gesucht wird er neben dem Programm, dann bei VPX
(`D:\VPin\Frontend Media` bei VPX in `D:\VPin\bin`), sonst gilt der Ordner aus *Menü › Optionen*.

| Unterordner | Verwendung, wenn die Liste im Rad gewählt ist |
|---|---|
| `Wheel`, dann `System` | Bild im Rad |
| `PlayField`, `GameHelp` | Hintergrund und Anleitung im Theme |
| `BackGlass`, `DMD`, `Topper` | Backglass-, ScoreView- und Topper-Fenster |
| `Audio` | Musik |
| `AudioLaunch` | Ton beim Öffnen der Liste |
| `Loading` | Ladevideo für Tische, die aus dieser Liste starten und kein eigenes haben |

- Eine Datei mit dem Namen der Playlist gilt automatisch, mit oder ohne `pl_`, etwa `pl_Williams.png`. Ein `s` am Ende
  ist notfalls egal. Gibt es die Liste mehrfach, hilft der ganze Pfad: `Solid State - Williams.png`.
- Navigation: `goback`, `All`, `playlist`, `pl_favs`, `pl_mostrecent`, `pl_mostplayed`.
- Zuordnung ändern: Leertaste auf der Liste, dann *Medien*; für die festen Einträge auch *Menü › Playlists › Medien der
  Navigation*. Je Art gibt es *Automatisch*, *Keins*, die Dateien des Unterordners mit Vorschau und die Dateiauswahl.
- Ohne eigene Datei erscheinen die Medien des ersten Tisches und ein eingebautes Wheel mit dem Namen der Liste.

## Loading-Videos

Das Video läuft im Playfield-Fenster, bis VPX im Log `Startup done` meldet, und wiederholt sich bei Bedarf.
Quer aufgenommene Videos werden im Hochkant-Fenster gedreht. Gesucht wird in dieser Reihenfolge:

1. `medias\(Loading) <Tischdatei>.mp4`, dann `medias\(Loading) <Ordner>.mp4`
2. das Ladevideo der geöffneten Playlist, sonst das der Liste darüber
3. weitere Ordner aus *Menü › Ladevideo*, auch mit Dateinamen ohne `(Loading)` wie bei PinUP Popper
4. das Ersatzvideo aus *Menü › Ladevideo*

Ohne Video erscheint der Ladebildschirm von VPX. Esc bricht den Start ab. Mit *Mindestdauer* läuft das Video länger,
als VPX lädt; der fertige Tisch ist dann schon zu hören, und Enter überspringt den Rest.

## Medien aufnehmen

F10 öffnet ein kleines Fenster vor dem laufenden Tisch. Zur Wahl stehen die Screens, die VPX in eigenen Fenstern zeigt
(Playfield, Backglass, ScoreView, Topper), Video oder Standbild und die Länge. Das Spiel läuft dabei weiter.

- Die Dateien kommen in den Ordner `medias` des Tisches, zum Beispiel `(Playfield) <Tischdatei>.mp4`, in der Größe des
  Fensters und mit 60 Bildern/s, ohne Ton.
- Vorhandene Dateien werden erst nach einem zweiten Enter ersetzt und landen im Papierkorb.
- F10 beendet vorzeitig. Wird der Tisch geschlossen, bleibt die Aufnahme bis dahin erhalten.
- Eine kleine Anzeige vor dem Tisch zeigt, wie lange die Aufnahme schon läuft, und danach, ob sie gespeichert wurde. Sie ist
  nicht in der Aufnahme. Unter Linux braucht sie Wayland oder einen Compositor.
- Läuft der Tisch in der Desktop-Ansicht, wird seine Aufnahme nicht in das hochkante Playfield des Themes gedreht. Aufnahmen
  von vor Version 1.3.4 müssen dafür neu gemacht werden.
- Auf einem Bildschirm mit HDR wird die Aufnahme so umgerechnet, dass das SDR-Weiß von Windows zu Weiß wird, wie ohne HDR.
  Sie ist dann höchstens so groß wie 1920 × 1080 (ein 4K-Playfield wird mit 1920 × 1080 aufgenommen), sonst reichen die 60 Bilder/s nicht.
- Auch VPX reagiert auf F10: Es schaltet den 3D-Modus um und zeichnet den Tisch kurz neu. Unter *Menü › Optionen* gibt es dafür F4 bis F9.

## Nicht enthalten

VR, die Medienaufnahme von VPX im Demo-Modus, Engine- und Plugin-Einstellungen gibt es nur in VPX selbst.

## Bauen

```
cargo build --release
cargo test
```

Unter Linux braucht das die Pakete `libasound2-dev`, `libudev-dev` und `pkg-config`. GitHub baut beide Fassungen nur
für ein Versions-Tag wie `v1.0.0` und veröffentlicht sie als Release.

`vpx_loader.exe --config-dir ORDNER --prefs ORDNER --window X,Y,B,H` hilft beim Testen mit getrennten Einstellungen.

## Lizenz

[GPL-3.0](LICENSE)
