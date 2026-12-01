# TouchCTL

**Low-latency keyboard & mouse mapping for Android games** (Free Fire, PUBG, etc.)

TouchCTL is an open-source tool that lets you control Android games with a PC keyboard and mouse by mapping keys/mouse actions to touch events. It wraps [scrcpy](https://github.com/Genymobile/scrcpy) for the video feed and injects touches via the scrcpy control socket when possible, with an `adb shell input` fallback.

## Features

- Config-based key mapping (WASD joystick, tap, hold, mouse-look / aim)
- Real touch down / move / up (multi-touch pointer ids) over the scrcpy control protocol
- Combined WASD joystick (diagonals, shared finger) and relative mouse aim with sensitivity
- Optimized scrcpy launch options for low latency (`--no-audio` by default, `--stay-awake` optional)
- First-run setup wizard and a `--test` mode to validate coordinates
- Cross-platform binaries: Windows `.exe`, Linux AppImage + `.deb` (see CI)
- Open source (MIT)

## Quick Start

1. Download the latest release for your OS, or build from source.
2. Connect your Android device with USB debugging enabled (`adb devices` must list it).
3. Run `touchctl` — the setup guide starts automatically on first launch and writes `~/.config/touchctl/freefire_default.json`.
4. Edit the JSON to place the virtual joystick, fire button and look pad (coordinates are 0.0–1.0 ratios).
5. Play: WASD moves, Space taps, left mouse button holds a look-finger and drags with the mouse. Esc or Ctrl+C stops.

## Usage

```bash
touchctl                          # start scrcpy (--no-control) + mapper
touchctl --no-scrcpy              # inject only (scrcpy already running)
touchctl --stay-awake             # honor scrcpy --stay-awake
touchctl --audio                  # enable scrcpy audio (off by default)
touchctl --adb-only               # force adb input (skip control socket)
touchctl --control-port 27183     # attach to an existing forwarded control socket
touchctl --test --screen 2400x1080
                                  # type key names, print pixel coords (no phone needed)
touchctl --test                   # same, but reads size via adb (errors if adb is missing)
touchctl --profile ./my.json --aim-sensitivity 2.5
```

scrcpy is started with `--no-control` so keys are not also typed into the phone. Pass `--scrcpy-control` if you want both.

## Mapping profile

Bindings use 0.0–1.0 ratios. Actions:

| action     | behaviour |
|------------|-----------|
| `tap`      | finger down + up at `(x,y)` |
| `hold`     | finger down on press, up on release |
| `joystick` | one shared finger; WASD / arrows (or `dir`) combine and drag from the stick centre |
| `aim`      | finger down at `(x,y)` on press; mouse moves drag it (`aim_sensitivity`) |

Optional profile fields: `joystick_x`, `joystick_y`, `joystick_radius`, `joystick_deadzone`, `aim_sensitivity`. Older 0.2.0 profiles (`name` + `bindings` only) still load.

## Building from source

Linux needs X11 development headers (`device_query` does **not** support Wayland):

```bash
# Debian / Ubuntu
sudo apt install libx11-dev pkg-config
cargo build --release
```

On Wayland, run under Xwayland or use `--test` to validate a profile without the live listener.

## License

MIT

---

*Built for gamers who want real keyboard/mouse control on mobile titles.*
