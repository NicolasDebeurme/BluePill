# Changelog

All notable changes to **BluePill** will be documented in this file.

## [0.3.2] - 2026-12-02

### Added
- **SteelSeries Wireless Mice (2.4 GHz dongle & USB-C)** : support natif des **Aerox 3 / 5 / 9 Wireless** (dont Aerox 3 Snow `0x1838`), **Prime Wireless** et **Rival 3 Wireless** via HID (`mi_03`).
- **Apple AirPods & Beats** : lecture de la batterie via les annonces BLE *Apple Proximity Pairing* en mode passif avec filtre OS (actif uniquement quand une paire est connectée, 0 % CPU au repos).
- **Samsung Galaxy Buds** : lecteur natif WinRT Bluetooth RFCOMM/SPP (Buds, Buds+, Live, Pro, Buds2, Buds2 Pro, FE, Buds3/Pro, Buds4/Pro) avec vérification CRC16-CCITT.
- **Détail Gauche / Droite / Boîtier (`G / D / B`)** : affiché sur une 2e ligne dans l'infobulle au survol (avec couleur et éclair de charge individuels), dans le menu tray et dans `--diag` dès qu'un périphérique le fournit (AirPods, Beats, Galaxy Buds).
- **Slider d'opacité temps réel (`0.00` → `1.00`)** : accessible depuis les paramètres (`🎚️ Opacité de l'overlay`), avec opacité par défaut plus discrète (`0.78`), aperçu en direct sur le panneau du slider, molette/clavier et sauvegarde dans `config.toml`.
- **Mise à l'échelle multi-écrans & haute résolution (DPI / 1440p / 4K)** : rendu SDF vectoriel natif adapté à chaque écran (`max(DPI, résolution)`) avec redimensionnement automatique lors du glisser-déposer ou du changement d'écran.
- **Diagnostic release amélioré** : `bluepill.exe --diag` s'attache désormais à la console parente même en build release et affiche la trace détaillée des interfaces HID/BLE/RFCOMM.

### Fixed
- **Logitech HID++ 2.0 (G PRO X Wireless, récepteurs Lightspeed / Unifying / Bolt)** : réécriture en I/O overlapped avec timeouts propres (`CancelIoEx`), sondage parallèle des interfaces/slots `0x01..=0x06`, filtrage strict par `sw_id` pour cohabiter avec G HUB et support des collections 20/64 octets.
- **Classification d'icônes** : priorité Souris/Clavier avant les mots-clés de marque pour éviter qu'une souris (`SteelSeries Aerox 3`, `PRO X SUPERLIGHT`) ne soit classée en casque, et ajout de nombreuses marques audio (Jabra, Soundcore, Nothing Ear, Marshall, Shokz, FreeBuds, LinkBuds, etc.).
- **Scan asynchrone hors thread UI** : les scans de batterie ne bloquent plus le survol, le déplacement ni le menu tray.

## [0.3.1] - 2026-12-01

### Fixed
- Compensation de la surtension de charge Li-Po (`0x1F20`) sur les casques Logitech sans fil (PRO X Wireless, G733, G935).

## [0.3.0] - 2026-12-01

### Added
- Support multi-marques HID 2.4 GHz (casques SteelSeries Arctis/Nova, Corsair Void/HS70, HyperX Cloud Alpha/Flight, souris/claviers Razer, manettes Sony DualSense/DualShock 4).
- Infobulle flottante au survol d'un périphérique.
- Animation de charge fluide + éclair cyan.
- Raccourci global `Ctrl+Alt+B` pour afficher/masquer l'overlay.
- Vérificateur de mises à jour GitHub Releases natif via `WinHttp`.

## [0.2.0] - 2026-12-01

### Added
- Design compact sans bordure, forme circulaire quand un seul périphérique est affiché, poignée grip + engrenage au survol et menu de paramètres persistant.
- Publication automatique des GitHub Releases sur tag `v*`.

## [0.1.0] - 2026-11-30

### Added
- Première version de BluePill : HUD Windows ultra-léger (< 5 Mo RAM, 0 % CPU au repos) pour Windows PnP Bluetooth, Logitech HID++ 2.0 et BLE GATT, avec glisser-déposer et sélecteur multi-écrans.
