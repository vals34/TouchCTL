# TouchCTL — premier lancement / first run

Le guide d’usage est le [README](README.md), en français et en anglais.

Version actuelle : miroir H.264. `adb` doit être dans le `PATH`. Le fichier officiel `scrcpy-server` **5.0.1** se passe avec `--server` (il n’est pas embarqué). Pas de FFmpeg, pas de Qt.

```bash
cargo build --release
./target/release/touchctl --server /chemin/vers/scrcpy-server
```
