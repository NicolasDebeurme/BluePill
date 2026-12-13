# Changelog

All notable changes to **BluePill** will be documented in this file.

## [0.6.0] - 2026-12-13

### Added
- **Panneau Tray Flyout (Windows)** : un clic gauche sur l'icône de la barre des tâches ouvre désormais un panneau dark-glass ancré au-dessus du systray listant les périphériques (anneau de batterie, barre de progression, pourcentage, éclair de charge et détail `G / D / B` pour les écouteurs), avec boutons rapides **Actualiser**, **Paramètres** et bascule **Overlay flottant ON/OFF** (le clic droit ouvre toujours le menu contextuel).
- **Icône dynamique de la barre des tâches (HiDPI 32×32)** : remplace l'icône statique 16×16 par un rendu vectoriel reflétant en temps réel l'appareil connecté ayant la batterie la plus faible (anneau coloré, glyphe du périphérique et éclair de charge, ou pilule BluePill par défaut si aucun appareil n'est connecté).

## [0.5.3] - 2026-12-07

### Added
- **Auto-mise à jour complète multi-plateformes (`--update` + menus)** :
  - **Windows** : `bluepill.exe --update` et le bouton *Vérifier les mises à jour* du System Tray téléchargent désormais directement le nouveau `bluepill.exe` via `WinHttp`, valident l'en-tête PE (`MZ` / `PE`), remplacent l'exécutable en place (`bluepill.exe` → `.old` nettoyé automatiquement au redémarrage) et relancent l'overlay automatiquement depuis le menu Tray.
  - **Linux (Wayland `wlr-layer-shell` & X11)** : ajout du bouton **`METTRE A JOUR`** dans le panneau de réglages dark-glass (en plus de GNOME et du CLI `--update`).

## [0.5.2] - 2026-12-04

### Added
- **Mise à jour automatique Linux (`--update`)** : vérifie la dernière release GitHub, télécharge le nouveau binaire (`curl`/`wget`, vérification d'en-tête ELF), remplace `~/.local/bin/bluepill` et met à jour l'extension GNOME si elle est installée.
- **Bouton « Mettre à jour BluePill »** directement dans le menu déroulant de l'extension GNOME (avec notification desktop).

## [0.5.1] - 2026-12-04

### Fixed
- **Compatibilité GNOME 51 / 52 (Fedora)** : ajout de `"51"` et `"52"` dans `shell-version` (`metadata.json`) et remplacement de la propriété `St.BoxLayout.vertical` (supprimée dans GNOME Shell 51) par `orientation = Clutter.Orientation.VERTICAL` (avec repli automatique pour GNOME 45–47).

## [0.5.0] - 2026-12-04

### Added
- **Intégration native GNOME Shell 45+ (Fedora, Ubuntu, Debian)** :
  - Nouvelle extension GNOME Shell (`packaging/linux/gnome-extension/bluepill@bluepill.app/`) combinant un **indicateur natif dans la barre supérieure** (`PanelMenu.Button` avec menu déroulant détaillé `G / D / B`) et la **pilule flottante en overlay** rendue directement dans le shell GNOME (`Main.layoutManager.addChrome`, toujours au-dessus des fenêtres Wayland, glisser-déposer, tooltip au survol et slider d'opacité).
  - **Installation en 1 commande (`--install-gnome`) & auto-installation sous GNOME Wayland** : l'extension et `99-bluepill.rules` sont embarqués directement dans `bluepill-linux-x64` (`~/.local/bin/bluepill`, activation automatique et installation des règles `udev` via `pkexec`).
  - **Nouveau mode CLI `--json`** (ainsi que `--set`, `--toggle-device`, `--uninstall-gnome`, `--help`) pour alimenter l'extension à **0 % CPU au repos** sans dépendance supplémentaire.

### Fixed
- **Lien `99-bluepill.rules` (404) dans GitHub Releases** : correction du workflow `.github/workflows/release.yml` pour publier directement `99-bluepill.rules` à la racine des assets de release.
- **Backend X11 / XWayland (`x11.rs`)** : configuration de la taille/position et rendu initial avant `map_window`, ajout de `WM_CLASS`, `StackMode::ABOVE` et `_NET_WM_STATE_SKIP_TASKBAR`/`PAGER`.

## [0.4.1] - 2026-12-03

### Added
- **Logitech PRO X 2 LIGHTSPEED & protocole Centurion (`0x51`)** : support natif des nouveaux casques sans fil Logitech utilisant le protocole propriétaire Centurion (trames 64 octets sur Report ID `0x51` / `UsagePage 0xFFA0`, dont le PRO X 2 LIGHTSPEED `046d:0af7`), avec lecture du pourcentage et de l'état de charge sous Windows et Linux, ainsi que la feature `0x0104` (`CENTURION_BATTERY_SOC`) en fallback HID++ 2.0.
- **Diagnostic Centurion (`--diag`)** : affichage de la trace hexadécimale des trames `0x51` reçues pour faciliter le débogage des casques Logitech récents.

## [0.4.0] - 2026-12-02

### Added
- **Support Linux (Wayland `wlr-layer-shell` + X11)** :
  - Overlay natif **Wayland** (`zwlr_layer_shell_v1` + `memfd_create` SHM + mise à l'échelle `wl_output`) pour KDE Plasma 6, Hyprland, Sway, Cosmic, Niri, Wayfire, SteamOS/Bazzite, etc.
  - Fallback automatique vers **X11** (`x11rb` ARGB 32-bit, `RandR` multi-écrans, `XShape` click-through, drag-and-drop direct ; forçable via `--x11`).
  - Panneau de paramètres dark-glass intégré (clic droit ou engrenage) avec slider d'opacité temps réel (`0.00` → `1.00`), choix du coin, affichage `%`, appareils hors-ligne et actualisation.
  - Lecture native Linux des batteries via `/sys/class/power_supply/*` + fallback `upower -d` (BlueZ), `/dev/hidraw*` avec parseur de descripteur HID pur Rust pour tous les dongles 2.4 GHz (Logitech HID++, SteelSeries casques & souris, Corsair, HyperX, Razer, Sony), et socket RFCOMM `AF_BLUETOOTH` pour **Samsung Galaxy Buds** (`G / D / B`).
  - Configuration XDG (`~/.config/bluepill/config.toml`), autostart `~/.config/autostart/bluepill.desktop`, règles udev (`packaging/linux/99-bluepill.rules`) et publication automatique du binaire `bluepill-linux-x64` dans GitHub Releases.

### Changed
- Unification de la couche HID (`hidio.rs`) entre Windows et Linux : réduction de la taille du binaire Windows release (~525 KB) et suppression des anciens threads HID bloquants dans `hid_brands.rs`.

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
