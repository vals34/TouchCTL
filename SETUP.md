# TouchCTL — Guide de premier lancement

## Prérequis

1. **Android** : mode développeur + débogage USB activé
2. **PC** : ADB installé (`adb devices` doit voir le téléphone)
3. **scrcpy** : installé et dans le PATH (recommandé)

## Premier lancement

1. Lance `touchctl` (ou le .exe / AppImage)
2. Le setup s’ouvre automatiquement
3. Un profil par défaut `freefire_default.json` est créé dans `~/.config/touchctl/`
4. Édite le JSON pour ajuster les positions des touches (coordonnées 0.0–1.0)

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

Actions prévues : `tap`, `hold`, `swipe`, `joystick`, `aim`.

## Latence

- Utilise les options scrcpy `--max-fps=60 --video-bit-rate=8M --no-audio` (ou plus)
- Mode UHID si possible pour une meilleure réactivité
- Objectif : < 50 ms de bout en bout

## Prochaines étapes (roadmap)

- [ ] Client scrcpy complet en Rust (protocole + décodage)
- [ ] Interface graphique de mapping visuel
- [ ] Injection de touches en temps réel
- [ ] Packagings AppImage + .deb automatiques
- [ ] Templates pour Free Fire, PUBG, COD Mobile, etc.
