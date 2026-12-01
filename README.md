# TouchCTL

**Low-latency keyboard & mouse mapping for Android games** (Free Fire, PUBG, etc.)

TouchCTL is an open-source tool that lets you control Android games with a PC keyboard and mouse by mapping keys/mouse actions to touch events. It is designed for minimal latency and ships with a guided setup on first launch.

## Features

- Visual / config-based key mapping (WASD joystick, fire buttons, aim, macros…)
- Optimized scrcpy launch options for low latency
- First-run setup wizard (device detection, ADB check, mapping templates)
- Cross-platform binaries: Windows `.exe`, Linux AppImage + `.deb`
- Open source (MIT)

## Quick Start

1. Download the latest release for your OS.
2. Run the binary — the setup guide starts automatically on first launch.
3. Connect your Android device with USB debugging enabled.
4. Create or load a mapping profile for your game.

## Building from source

```bash
cargo build --release
```

## License

MIT

---

*Built for gamers who want real keyboard/mouse control on mobile titles.*
