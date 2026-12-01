# TouchCTL — Guide de premier lancement

## Prérequis

1. **Android** : mode développeur + débogage USB activé
2. **PC** : ADB installé (`adb devices` doit voir le téléphone)
3. **scrcpy** : installé et dans le PATH (recommandé, pour l’image et le socket de contrôle)
4. **Linux** : session **X11** (ou Xwayland). `device_query` ne fonctionne pas sous Wayland natif. Pour compiler : `sudo apt install libx11-dev pkg-config`

## Premier lancement

1. Lance `touchctl` (ou le .exe / AppImage)
2. Le setup s’ouvre automatiquement et crée `~/.config/touchctl/freefire_default.json`
3. Édite le JSON pour ajuster les positions (coordonnées 0.0–1.0)
4. Par défaut : WASD = joystick virtuel, Espace = tap, clic gauche = visée (glissé relatif)

## Modes utiles

```bash
touchctl --test --screen 2400x1080   # valider le mapping sans téléphone
touchctl --test                      # idem, taille lue via adb (erreur claire si adb absent)
touchctl --no-scrcpy                 # injection seule, scrcpy déjà ouvert
touchctl --adb-only                  # forcer adb `input` (pas de socket scrcpy)
touchctl --stay-awake                # transmet --stay-awake à scrcpy
touchctl --audio                     # réactive le son scrcpy (coupé par défaut)
```

Arrêt : **Échap** ou **Ctrl+C**. scrcpy est lancé avec `--no-control` pour éviter le double input.

## Mapping

Exemple de binding :

```json
{
  "key": "space",
  "x": 0.85,
  "y": 0.75,
  "action": "tap"
}
```

Actions : `tap` (impulsion), `hold` (doigt posé jusqu’à la relâche), `joystick` (un doigt partagé, directions combinées, champ `dir` : up/down/left/right), `aim` (glissé souris relatif, `aim_sensitivity`).

Champs optionnels du profil : `joystick_x`, `joystick_y`, `joystick_radius`, `joystick_deadzone`, `aim_sensitivity`.

## Injection

1. Socket de contrôle scrcpy (`INJECT_TOUCH_EVENT`, un `pointer_id` par doigt) — via un `scrcpy-server` secondaire (video=false, control=true) ou `--control-port`
2. Sinon, repli `adb shell input motionevent` (DOWN/MOVE/UP). Le multi-touch (joystick + visée en même temps) n’est pas fiable dans ce mode.
3. Sur les Android trop anciens, approximation par `tap` / `swipe`. Un vrai hold demande le socket ou `sendevent`.

## Latence

- Options scrcpy : `--max-fps=60 --video-bit-rate=8M --no-audio` (remettre le son avec `--audio`)
- Objectif : < 50 ms de bout en bout (le socket de contrôle est bien plus réactif qu’`adb input`)

## Prochaines étapes (roadmap)

- [x] Injection de touches en temps réel (tap / hold / joystick / aim)
- [ ] Interface graphique de mapping visuel
- [ ] Mesure de latence et réglages fins
- [ ] Packagings AppImage + .deb automatiques
- [ ] Templates pour Free Fire, PUBG, COD Mobile, etc.
