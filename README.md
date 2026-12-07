# TouchCTL

Clone Rust de [QtScrcpy](https://github.com/barry-ran/QtScrcpy) (Apache-2.0). Cette version est le socle vidéo : liste d’appareils, miroir H.264, socket de contrôle. Les keymaps, la barre d’outils et le multi-appareils viendront ensuite.

Rust clone of [QtScrcpy](https://github.com/barry-ran/QtScrcpy) (Apache-2.0). This version is the video foundation: device list, H.264 mirror, control socket. Keymaps, the toolbar and multi-device come later.

## Lancer / Run

Il faut `adb` dans le `PATH` et le fichier officiel **scrcpy-server 5.0.1** (il n’est pas dans ce binaire). OpenGL 3.3, ou 3.1 en profil de compatibilité. Pas de FFmpeg, pas de Qt, pas de Vulkan.

You need `adb` on `PATH` and the official **scrcpy-server 5.0.1** file (it is not inside this binary). OpenGL 3.3, or 3.1 compatibility profile. No FFmpeg, no Qt, no Vulkan.

```bash
# Debian / Ubuntu / Linux Mint — en-têtes pour compiler, pas pour exécuter un Qt ou un FFmpeg
sudo apt install pkg-config g++ libx11-dev libxi-dev libxcursor-dev libxrandr-dev libxkbcommon-dev libgl1-mesa-dev nasm
cargo build --release
./target/release/touchctl --server /chemin/vers/scrcpy-server
```

Le fichier est aussi cherché dans `TOUCHCTL_SCRCPY_SERVER`, à côté de l’exécutable, dans le répertoire courant, puis `/usr/local/share/scrcpy/scrcpy-server` et `/usr/share/scrcpy/scrcpy-server`.

USB : débogage activé, choisir l’appareil, **Démarrer / Start**. Wi-Fi : adresse IP, port 5555, **Activer TCP/IP** sur un appareil USB puis **Connecter**. **Échap** ferme le miroir. Le clavier n’est lu que lorsque la fenêtre a le focus.

```bash
touchctl --max-size 1280 --bit-rate 8000000 --max-fps 60
touchctl --serial SERIAL --stay-awake --server ./scrcpy-server
```

Linux : session X11 (Cinnamon / XWayland). Le binaire Linux de la CI est construit sur Ubuntu 24.04 (glibc 2.39).

## Ce que cette version ne fait pas / Not in this version

Keymaps, injection clavier-souris de jeu, barre d’outils, réglages visuels, enregistrement, capture, always-on-top, glisser-déposer, groupe d’appareils. Un binaire unique qui embarquerait `adb` et `scrcpy-server` n’est pas dans cette version.

## Crédits / Credits

- [scrcpy](https://github.com/Genymobile/scrcpy) 5.0.1, Apache-2.0 — protocole et serveur officiel, fourni par l’utilisateur.
- [QtScrcpy](https://github.com/barry-ran/QtScrcpy), Apache-2.0 — comportement visé. Le code de TouchCTL ne copie pas QtScrcpy.
- Décodage H.264 : [OpenH264](https://github.com/cisco/openh264) de Cisco, BSD-2-Clause, compilé dans le binaire. Voir `NOTICE`.

## Licence / License

Code TouchCTL : MIT (`LICENSE`). Composants tiers : `NOTICE`.
