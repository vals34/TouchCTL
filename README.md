# TouchCTL

Clone Rust de [QtScrcpy](https://github.com/barry-ran/QtScrcpy) (Apache-2.0). Plusieurs fenêtres de miroir, keymaps, barre d’outils, contrôle de groupe.

Rust clone of [QtScrcpy](https://github.com/barry-ran/QtScrcpy) (Apache-2.0). Several mirror windows, keymaps, toolbar, group control.

## Lancer / Run

adb (Platform-Tools 34.0.4) et **scrcpy-server 5.0.1** sont dans le binaire. Rien à installer à côté. OpenGL 3.3, ou 3.1 en profil de compatibilité. Pas de FFmpeg, pas de Qt, pas de Vulkan.

adb (Platform-Tools 34.0.4) and **scrcpy-server 5.0.1** are inside the binary. Nothing to install beside it. OpenGL 3.3, or 3.1 compatibility profile. No FFmpeg, no Qt, no Vulkan.

Un serveur adb déjà lancé sur `127.0.0.1` et `ANDROID_ADB_SERVER_PORT` (5037 par défaut) est réutilisé, quel que soit son numéro de protocole. TouchCTL n’envoie jamais `host:kill` et n’exécute jamais le client `adb` officiel. L’adb embarqué ne démarre que si ce port est fermé, depuis un cache nommé par l’empreinte (`$XDG_CACHE_HOME/touchctl/adb/…`, `%LOCALAPPDATA%\TouchCTL\adb\…`). Le jar est poussé en mémoire vers `/data/local/tmp/scrcpy-server.jar`.

A server already listening on `127.0.0.1` and `ANDROID_ADB_SERVER_PORT` (default 5037) is reused, whatever its protocol number. TouchCTL never sends `host:kill` and never runs the official `adb` client. The embedded adb starts only when that port is closed, from a cache directory named with its fingerprint (`$XDG_CACHE_HOME/touchctl/adb/…`, `%LOCALAPPDATA%\TouchCTL\adb\…`). The jar is pushed from memory to `/data/local/tmp/scrcpy-server.jar`.

Le pilote USB (Google USB Driver ou WinUSB) n’est pas embarqué. Sans lui, la liste d’appareils reste vide. `touchctl --licenses` affiche l’Apache-2.0 et le NOTICE de Platform-Tools.

The USB driver (Google USB Driver or WinUSB) is not embedded. Without it the device list stays empty. `touchctl --licenses` prints the Apache-2.0 text and the Platform-Tools NOTICE.

```bash
# Debian / Ubuntu / Linux Mint — en-têtes pour compiler, pas pour exécuter un Qt ou un FFmpeg
sudo apt install pkg-config g++ libx11-dev libxi-dev libxcursor-dev libxrandr-dev libxkbcommon-dev libgl1-mesa-dev nasm
cargo build --release
./target/release/touchctl
```

USB : débogage activé, choisir l’appareil, **Démarrer / Start**. Chaque appareil s’ouvre dans sa fenêtre ; la liste reste ouverte. Wi-Fi : adresse IP, port 5555, **Activer TCP/IP** sur un appareil USB puis **Connecter**. **Échap** ferme la fenêtre du miroir hors mode jeu. Le clavier n’est lu que par la fenêtre qui a le focus. **Grp** sur deux miroirs envoie la saisie du miroir actif aux autres du groupe, en ramenant les touches à la taille de chaque image.

USB: debugging on, pick the device, **Start**. Each device opens in its own window; the list stays open. Wi-Fi: IP address, port 5555, **Enable TCP/IP** on a USB device, then **Connect**. **Esc** closes that mirror window outside game mode. The keyboard is read only by the focused window. **Grp** on two mirrors sends the active mirror’s input to the others in the group, scaled to each frame.

Un keymap QtScrcpy se charge avec `--keymap fichier.json` (ou le champ de la fenêtre). **~** (`Key_QuoteLeft`, ou la `switchKey` du fichier) bascule souris libre et mode jeu. En souris libre, le clic gauche est un toucher, le clic droit Retour, la molette un défilement, le texte saisi est injecté. En mode jeu : click, click twice, click multi, steer wheel, drag, visée (`mouseMoveMap`) et touche Android.

```bash
touchctl --keymap keymap/example.json
```

```bash
touchctl --max-size 1280 --bit-rate 8000000 --max-fps 60
touchctl --serial SERIAL --stay-awake
```

Avant de démarrer : débit, taille max, images/s, rester éveillé. La fenêtre peut rester devant ou perdre son cadre. La barre à droite du miroir envoie notifications, réglages, rotation, écran, alimentation, volume, applications, menu, accueil, retour, capture PNG, enregistrement et presse-papiers. L’enregistrement est un fichier H.264 brut (`touchctl-<série>.h264`), pas un MP4. La capture est un PNG. Un fichier déposé est poussé par l’adb embarqué vers `/sdcard/Download` ; un `.apk` est installé avec `pm install`. Rester éveillé, le débit, la taille et les images/s s’appliquent au prochain démarrage.

Before Start: bitrate, max size, frame rate, stay awake. The window can stay on top or drop its frame. The bar on the right of the mirror sends notifications, settings, rotation, screen power, power, volume, apps, menu, home, back, a PNG screenshot, recording and the clipboard. Recording is a raw H.264 file (`touchctl-<serial>.h264`), not an MP4. A screenshot is a PNG. A dropped file is pushed with the embedded adb to `/sdcard/Download`; an `.apk` is installed with `pm install`. Stay awake, bitrate, size and frame rate apply on the next start.

Linux : session X11 (Cinnamon / XWayland). Le binaire Linux de la CI est construit sur Ubuntu 24.04 (glibc 2.39).

## Ce que cette version ne fait pas / Not in this version

Pas d’audio, pas de caméra, pas d’UHID.

No audio, no camera, no UHID.

## Crédits / Credits

- [scrcpy](https://github.com/Genymobile/scrcpy) 5.0.1, Apache-2.0 — protocole et serveur officiel, embarqué.
- Android SDK Platform-Tools 34.0.4, Apache-2.0 — adb embarqué (et les DLL Windows).
- [QtScrcpy](https://github.com/barry-ran/QtScrcpy), Apache-2.0 — comportement visé. Le code de TouchCTL ne copie pas QtScrcpy.
- Décodage H.264 : [OpenH264](https://github.com/cisco/openh264) de Cisco, BSD-2-Clause, compilé dans le binaire. Voir `NOTICE`.

## Licence / License

Code TouchCTL : MIT (`LICENSE`). Composants tiers : `NOTICE` et `touchctl --licenses`.
