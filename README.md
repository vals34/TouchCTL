# TouchCTL

Clone Rust de [QtScrcpy](https://github.com/barry-ran/QtScrcpy) (Apache-2.0) : miroir H.264, saisie, keymaps, barre d’outils, plusieurs appareils. adb et scrcpy-server sont dans le binaire.

Rust clone of [QtScrcpy](https://github.com/barry-ran/QtScrcpy) (Apache-2.0): H.264 mirror, input, keymaps, toolbar, several devices. adb and scrcpy-server are inside the binary.

## Compiler / Build

Linux Mint 22, Ubuntu 24.04 ou Debian récent, session X11. Les paquets ci-dessous servent à compiler. À l’exécution il n’y a ni Qt, ni FFmpeg, ni Vulkan. OpenGL 3.3 suffit (3.1 en profil de compatibilité).

Linux Mint 22, Ubuntu 24.04 or a recent Debian, on an X11 session. The packages below are for compiling. At runtime there is no Qt, no FFmpeg and no Vulkan. OpenGL 3.3 is enough (3.1 in a compatibility profile).

```bash
sudo apt install pkg-config g++ libx11-dev libxi-dev libxcursor-dev libxrandr-dev libxkbcommon-dev libgl1-mesa-dev nasm
cargo build --release
./target/release/touchctl
```

Un tag `v*` lance la CI (Ubuntu 24.04, glibc 2.39, et Windows) et publie `touchctl-linux-x86_64` et `touchctl-windows-x86_64.exe`. Le fichier de workflow n’est pas modifié par le guide.

A `v*` tag runs CI (Ubuntu 24.04, glibc 2.39, and Windows) and publishes `touchctl-linux-x86_64` and `touchctl-windows-x86_64.exe`. This guide does not change the workflow file.

## Lancer / Launch

Rien à installer à côté du binaire : adb (Platform-Tools 34.0.4) et **scrcpy-server 5.0.1** sont dedans. `touchctl --licenses` affiche le texte Apache-2.0 et le NOTICE de Platform-Tools.

Nothing to install beside the binary: adb (Platform-Tools 34.0.4) and **scrcpy-server 5.0.1** are inside it. `touchctl --licenses` prints the Apache-2.0 text and the Platform-Tools NOTICE.

Un serveur adb déjà à l’écoute sur `127.0.0.1` et `ANDROID_ADB_SERVER_PORT` (5037 par défaut) est réutilisé, quel que soit son numéro de protocole. TouchCTL n’envoie jamais `host:kill` et n’exécute jamais le client `adb` du `PATH`. L’adb embarqué ne démarre que si ce port est fermé, depuis un cache nommé par l’empreinte (`$XDG_CACHE_HOME/touchctl/adb/…`, `%LOCALAPPDATA%\TouchCTL\adb\…`). Le jar est poussé en mémoire vers `/data/local/tmp/scrcpy-server.jar`.

A server already listening on `127.0.0.1` and `ANDROID_ADB_SERVER_PORT` (default 5037) is reused, whatever its protocol number. TouchCTL never sends `host:kill` and never runs the `adb` client from `PATH`. The embedded adb starts only when that port is closed, from a cache directory named with its fingerprint (`$XDG_CACHE_HOME/touchctl/adb/…`, `%LOCALAPPDATA%\TouchCTL\adb\…`). The jar is pushed from memory to `/data/local/tmp/scrcpy-server.jar`.

```bash
touchctl
touchctl --serial SERIAL --max-size 1280 --bit-rate 8000000 --max-fps 60 --stay-awake
touchctl --keymap keymap/example.json
```

| Option | Rôle / Role |
| --- | --- |
| `--serial` | Ouvre cet appareil au premier rafraîchissement. Opens that device on the first refresh. |
| `--max-size` | Plus grand côté de la vidéo, en pixels. 0 garde la taille de l’appareil. Défaut 1280. Longer side of the video, in pixels. 0 keeps the device size. Default 1280. |
| `--bit-rate` | Débit en bits/s. Défaut 8 000 000. Bitrate in bits/s. Default 8000000. |
| `--max-fps` | Images/s. 0 laisse le défaut du serveur. Défaut 60. Frames/s. 0 leaves the server default. Default 60. |
| `--stay-awake` | Demande au serveur de garder l’écran éveillé pendant la session. Asks the server to keep the screen awake for the session. |
| `--keymap` | Fichier JSON au format QtScrcpy. QtScrcpy JSON file. |
| `--licenses` | Affiche les licences tierces et quitte. Prints the third-party licenses and exits. |

La fenêtre qui s’ouvre est la liste. Chaque **Démarrer / Start** ajoute une fenêtre de miroir. Les réglages de débit, taille, images/s et « rester éveillé » sont lus au moment du démarrage.

The window that opens is the list. Each **Start** adds a mirror window. Bitrate, size, frame rate and stay-awake are read when that window starts.

## USB

Activer le débogage USB, accepter l’empreinte de l’ordinateur, **Actualiser / Refresh**, double-clic ou **Démarrer / Start**. Le pilote USB (Google USB Driver ou WinUSB) n’est pas dans le binaire : sans lui, la liste reste vide sous Windows.

Turn on USB debugging, accept the computer’s key, **Refresh**, then double-click or **Start**. The USB driver (Google USB Driver or WinUSB) is not in the binary: without it the list stays empty on Windows.

## Wi-Fi

1. L’appareil est encore en USB et autorisé.
2. Noter l’adresse, ou laisser le champ vide : TouchCTL lit l’IPv4 du Wi-Fi.
3. Port `5555`, **Activer TCP/IP (USB)**, puis **Connecter**.
4. Le téléphone apparaît en `ip:port`. **Démarrer / Start**.
5. **Déconnecter** retire une entrée TCP.

1. The device is still on USB and authorized.
2. Type the address, or leave it empty: TouchCTL reads the Wi-Fi IPv4.
3. Port `5555`, **Enable TCP/IP (USB)**, then **Connect**.
4. The phone shows up as `ip:port`. **Start**.
5. **Disconnect** removes a TCP entry.

Le téléphone et l’ordinateur sont sur le même réseau. Après un redémarrage du téléphone, refaire **Connecter**.

The phone and the computer are on the same network. After the phone reboots, **Connect** again.

## Keymaps

Le JSON est celui de QtScrcpy : `switchKey`, `mouseMoveMap`, `keyMapNodes`. Les types lus sont `KMT_CLICK`, `KMT_CLICK_TWICE`, `KMT_CLICK_MULTI`, `KMT_STEER_WHEEL`, `KMT_DRAG`, `KMT_MOUSE_MOVE` (via `mouseMoveMap`) et `KMT_ANDROID_KEY`. Les positions sont des fractions de l’image, origine en haut à gauche. Un nœud illisible est ignoré. Sans `switchKey`, ou avec un `mouseMoveMap` cassé, le fichier est refusé. La dernière liaison gagne.

The JSON is QtScrcpy’s: `switchKey`, `mouseMoveMap`, `keyMapNodes`. The types read are `KMT_CLICK`, `KMT_CLICK_TWICE`, `KMT_CLICK_MULTI`, `KMT_STEER_WHEEL`, `KMT_DRAG`, `KMT_MOUSE_MOVE` (through `mouseMoveMap`) and `KMT_ANDROID_KEY`. Positions are fractions of the frame, origin at the top left. A node that cannot be read is skipped. Without `switchKey`, or with a broken `mouseMoveMap`, the file is rejected. The last binding wins.

`keymap/example.json` est un exemple d’origine, pas une copie d’un keymap de jeu. `--keymap` ou le champ **Charger / Load** l’installe. Le charger pendant qu’un miroir est ouvert met à jour ce miroir.

`keymap/example.json` is an original example, not a copy of a game keymap. `--keymap` or the **Load** field installs it. Loading it while a mirror is open updates that mirror.

**~** (`Key_QuoteLeft`, ou la `switchKey` du fichier) bascule souris libre et mode jeu. La touche de bascule n’est pas aussi tapée comme texte.

**~** (`Key_QuoteLeft`, or the file’s `switchKey`) switches free mouse and game mode. The switch key is not also typed as text.

Souris libre, sans keymap ou après la bascule :

- clic gauche : toucher à l’endroit du curseur, dans l’image (les bandes noires ne comptent pas)
- clic droit : Retour ; clic milieu : Accueil ; bouton retour de la souris : applications récentes
- molette : défilement
- le texte saisi est injecté, y compris en AZERTY
- **Échap** ferme cette fenêtre de miroir

Free mouse, with no keymap or after the switch:

- left click: a touch where the cursor is, inside the picture (the black bars do not count)
- right click: Back; middle click: Home; mouse back button: recent apps
- wheel: scroll
- typed text is injected, including on an AZERTY layout
- **Esc** closes that mirror window

Mode jeu : seules les liaisons du fichier partent à l’appareil. Le texte libre et la molette non liée sont ignorés. **Échap** ne ferme pas la fenêtre. `switchMap` sur un clic relâche le pointeur et reste en mode jeu. `smallEyes` reprend la visée au point indiqué tant que la touche est tenue.

Game mode: only the file’s bindings go to the device. Free text and an unbound wheel are ignored. **Esc** does not close the window. `switchMap` on a click releases the pointer and stays in game mode. `smallEyes` restarts the aim at its point while the key is held.

Le clavier et la souris ne sont lus que pendant que la fenêtre du miroir a le focus. Une autre fenêtre du bureau ne pilote pas le téléphone.

The keyboard and the mouse are read only while the mirror window is focused. Another desktop window does not drive the phone.

Détails voulus, différents de QtScrcpy :

- un appui et son relâchement sont séparés d’au moins 50 ms
- le stick (`steer wheel`) est un disque dont le rayon est une fraction du petit côté, donc un cercle en paysage
- la visée capturée se recentre au lieu de rester collée au bord
- la taille d’image est relue à chaque paquet de session, y compris après une rotation
- pas de capture globale du clavier

Intended details, different from QtScrcpy:

- a press and its release are at least 50 ms apart
- the steer-wheel stick is a disk whose radius is a fraction of the short side, so it is a circle in landscape
- a captured aim recenters instead of sticking to the edge
- the frame size is read again on every session packet, including after a rotation
- there is no global keyboard grab

## Réglages et barre / Settings and the bar

Avant **Démarrer / Start** : débit, taille max, images/s, rester éveillé, toujours devant, sans cadre, enregistrer. Toujours devant et sans cadre s’appliquent tout de suite à la liste et aux miroirs. Les quatre premiers s’appliquent au prochain démarrage. Sans cadre, la barre de titre disparaît : **Échap** hors mode jeu ferme encore le miroir.

Before **Start**: bitrate, max size, frame rate, stay awake, always on top, frameless, record. Always on top and frameless apply at once to the list and the mirrors. The first four apply on the next start. Frameless hides the title bar: **Esc** outside game mode still closes the mirror.

La barre à droite du miroir, dans l’ordre de QtScrcpy :

| Bouton / Button | Action |
| --- | --- |
| Grp | Membre du groupe. In the group. |
| Ntf, Régl, Ferm | Panneaux notifications, réglages, fermeture. Notification panel, settings panel, collapse. |
| Rot | Rotation. Rotate. |
| Écr+, Écr- | Écran allumé, écran éteint. Screen on, screen off. |
| Alim, V+, V- | Alimentation, volume. Power, volume. |
| Apps, Menu, Acc, Ret | Applications, menu, accueil, retour. Apps, menu, home, back. |
| Cap | PNG `touchctl-<série>-N.png` dans le répertoire courant. PNG `touchctl-<serial>-N.png` in the current directory. |
| Rec | H.264 brut `touchctl-<série>.h264` (le nom du champ, plus le numéro de série). Pas un MP4. Raw H.264 `touchctl-<serial>.h264` (the field’s name, plus the serial). Not an MP4. |
| Pres | Copie le presse-papiers de l’appareil vers l’hôte. Copies the device clipboard to the host. |

Coller dans le miroir (hors mode jeu) envoie le texte à l’appareil et le colle. Copier demande le presse-papiers de l’appareil.

Pasting into the mirror (outside game mode) sends the text to the device and pastes it. Copy asks for the device clipboard.

Déposer un fichier sur la liste (appareil sélectionné et prêt) ou sur un miroir le pousse avec l’adb embarqué vers `/sdcard/Download/<nom>`. Un `.apk` est ensuite installé par `pm install -r`. Le nom ne garde que les lettres, chiffres, `.`, `-` et `_`.

Dropping a file on the list (a selected, ready device) or on a mirror pushes it with the embedded adb to `/sdcard/Download/<name>`. An `.apk` is then installed with `pm install -r`. The name keeps only letters, digits, `.`, `-` and `_`.

## Plusieurs appareils / Several devices

La liste reste ouverte. Un même numéro de série n’a qu’une fenêtre. Fermer un miroir arrête sa session. Fermer la liste arrête toutes les sessions.

The list stays open. One serial has one window. Closing a mirror stops its session. Closing the list stops every session.

**Grp** sur plusieurs miroirs : la saisie de celui qui a le focus est aussi envoyée aux autres membres. Les touches et le texte partent tels quels. Les touchers et le défilement sont ramenés à la taille d’image de chaque appareil (100×50 sur 200×100 devient 300×150 sur 600×300). Tant qu’un membre n’a pas encore de taille, ses touchers sont ignorés et ses touches passent. La capture PNG et l’enregistrement restent locaux. Le presse-papiers lu ne part pas vers le groupe ; un collage, si.

**Grp** on several mirrors: input from the one that has focus is also sent to the other members. Keys and text go as they are. Touches and scrolling are scaled to each device’s frame (100×50 on 200×100 becomes 300×150 on 600×300). Until a member has a frame size, its touches are skipped and its keys still go. The PNG capture and the recording stay local. A clipboard read is not sent to the group; a paste is.

## Limites / Limits

- Pas d’audio, pas de caméra, pas d’UHID, pas de plein écran dédié.
- L’enregistrement est un flux H.264 Annex-B. Un lecteur qui attend un MP4 ne l’ouvre pas. Un enregistrement commencé au milieu d’un GOP n’est décodable qu’à partir de la prochaine image clé ; la config SPS/PPS connue est écrite en tête.
- Linux : X11 (Cinnamon, ou XWayland). Le binaire Linux de la CI est construit sur Ubuntu 24.04.
- Le clavier n’est pas capturé en dehors de la fenêtre du miroir.
- Les tests unitaires ne branchent pas de téléphone. Ils couvrent l’écart des taps, le disque du stick, la visée, la rotation, les messages scrcpy et l’échelle du groupe.

- No audio, no camera, no UHID, no dedicated fullscreen.
- Recording is an Annex-B H.264 stream. A player that expects an MP4 will not open it. A recording started in the middle of a GOP decodes from the next key frame; the known SPS/PPS config is written at the front.
- Linux: X11 (Cinnamon, or XWayland). The Linux CI binary is built on Ubuntu 24.04.
- The keyboard is not grabbed outside the mirror window.
- The unit tests do not attach a phone. They cover tap gaps, the stick disk, aim, rotation, scrcpy messages and group scaling.

## Crédits / Credits

- [scrcpy](https://github.com/Genymobile/scrcpy) 5.0.1, Apache-2.0 — protocole et serveur officiel, embarqué.
- Android SDK Platform-Tools 34.0.4, Apache-2.0 — adb embarqué, et les DLL Windows qui vont avec.
- [QtScrcpy](https://github.com/barry-ran/QtScrcpy), Apache-2.0 — comportement visé (keymaps, barre). Le code de TouchCTL ne copie pas QtScrcpy.
- Décodage H.264 : [OpenH264](https://github.com/cisco/openh264) de Cisco, BSD-2-Clause, compilé dans le binaire. Voir `NOTICE`.

- [scrcpy](https://github.com/Genymobile/scrcpy) 5.0.1, Apache-2.0 — protocol and official server, embedded.
- Android SDK Platform-Tools 34.0.4, Apache-2.0 — embedded adb, and the Windows DLLs that go with it.
- [QtScrcpy](https://github.com/barry-ran/QtScrcpy), Apache-2.0 — the behavior aimed at (keymaps, bar). TouchCTL’s code does not copy QtScrcpy.
- H.264 decode: Cisco [OpenH264](https://github.com/cisco/openh264), BSD-2-Clause, compiled into the binary. See `NOTICE`.

## Licence / License

Code TouchCTL : MIT (`LICENSE`). Composants tiers : `NOTICE` et `touchctl --licenses`.

TouchCTL code: MIT (`LICENSE`). Third-party components: `NOTICE` and `touchctl --licenses`.
