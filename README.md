# 💊 BluePill — Zero-RAM Wireless & Bluetooth Battery HUD (Windows & Linux)

> **Ultra-lightweight native HUD overlay (`< 5 MB RAM`, `0% CPU` idle, `~525 KB` standalone binary)** displaying real-time battery levels for your Bluetooth and 2.4 GHz wireless peripherals (Headsets, Earbuds, Mice, Keyboards, Gamepads, Phones) with crisp SDF vector pictograms.

## ⬇️ Download / Téléchargement direct

- **Windows x64** : **[Télécharger `bluepill.exe`](https://github.com/NicolasDebeurme/BluePill/releases/latest/download/bluepill.exe)** — Un seul fichier portable (~525 KB), aucune installation requise.
  - *(Note Windows SmartScreen : comme le binaire open-source n'est pas signé par un certificat payant, Windows Defender peut afficher un avertissement au premier lancement. Clique sur **« Informations complémentaires » → « Exécuter quand même »**. Le binaire est compilé publiquement par GitHub Actions depuis ce code source.)*
- **Linux x64 (GNOME, Wayland `wlr-layer-shell`, X11)** : **[Télécharger `bluepill-linux-x64`](https://github.com/NicolasDebeurme/BluePill/releases/latest/download/bluepill-linux-x64)**
  ```bash
  chmod +x bluepill-linux-x64
  # Sur Fedora / Ubuntu (GNOME) : installe tout seul l'extension native + les règles USB
  ./bluepill-linux-x64 --install-gnome
  # Sur KDE Plasma, Hyprland, Sway, X11 (Linux Mint, XFCE...) :
  ./bluepill-linux-x64
  ```
  - *(Note [`99-bluepill.rules`](https://github.com/NicolasDebeurme/BluePill/releases/latest/download/99-bluepill.rules) : ce fichier donne l'accès non-root aux dongles USB 2.4 GHz `/dev/hidraw*` — Logitech, SteelSeries, Corsair, HyperX, Razer, Sony. Sur GNOME, `--install-gnome` l'installe automatiquement via une fenêtre de mot de passe ; pour les appareils Bluetooth classiques, il n'est même pas nécessaire.)*
- 📜 Voir l'historique complet des versions dans **[CHANGELOG.md](CHANGELOG.md)**.

---

## ✨ Features / Fonctionnalités

### 🇫🇷 En Français
- **Zéro RAM & Zéro CPU** : Écrit en **Rust pur** avec un moteur de rendu vectoriel SDF (Signed Distance Field) intégré — **aucune WebView, aucun Electron, ni GTK/Qt**. Consomme **~2 Mo de RAM** et **0 % de CPU** au repos.
- **Compatibilité Multi-Marques Hybride (Bluetooth + Dongles 2.4 GHz + Écouteurs + Manettes)** :
  1. **Bluetooth natif OS** : Windows PnP (`DEVPKEY_Bluetooth_Battery`) + BLE GATT (`0x180F`) ; Linux `/sys/class/power_supply/*` + `upower -d` (BlueZ). Couvre Sony WH/WF/LinkBuds, Bose QuietComfort, JBL, Sennheiser Momentum, Jabra, Soundcore, Nothing Ear, Marshall, Shokz, Huawei FreeBuds, Google Pixel Buds, Keychron, manettes Xbox & smartphones.
  2. **Apple AirPods & Beats** *(Windows)* : Lecture passive des annonces BLE *Apple Proximity Pairing* (`0x004C`, 0 % CPU quand déconnectés) avec détail **Gauche / Droite / Boîtier (`G / D / B`)**.
  3. **Samsung Galaxy Buds** *(Windows & Linux)* : Protocole natif Bluetooth RFCOMM/SPP (Buds, Buds+, Live, Pro, Buds2/2 Pro, FE, Buds3/3 Pro, Buds4/Pro, CRC16-CCITT) avec détail **Gauche / Droite / Boîtier (`G / D / B`)** et état de charge individuel.
  4. **Logitech HID++ 2.0 (Lightspeed / Unifying / Bolt)** : Casques (**PRO X Wireless**, G733, G535, G935) et récepteurs multi-appareils (slots `1..6` : **G Pro X Superlight**, G502, G305, G915, MX Master, MX Keys), sans G HUB et compatibles même si G HUB tourne en parallèle.
  5. **SteelSeries Wireless (2.4 GHz HID)** :
     - **Casques** : Arctis 1, 7, 7 2019, 7+, 7P, 7X, Pro, Nova 5 / 5X, Nova 7 / 7X / 7P (Gen 1 & Gen 2).
     - **Souris** : **Aerox 3 / 5 / 9 Wireless** (dont Aerox 3 Snow `0x1838`), **Prime Wireless**, **Rival 3 Wireless** (dongle 2.4 GHz & USB-C).
  6. **Corsair Wireless (2.4 GHz HID)** : Void, Void Pro, Void Elite, HS70 / HS70 Pro.
  7. **HyperX Wireless (2.4 GHz HID)** : Cloud Alpha Wireless, Cloud Flight.
  8. **Razer Wireless (2.4 GHz HID)** : Souris & claviers sans fil Razer (Viper, DeathAdder, Basilisk, Orochi, Naga, BlackWidow).
  9. **Sony PlayStation (USB & Bluetooth HID)** : Manettes **PS5 DualSense / DualSense Edge** et **PS4 DualShock 4**.
- **Design Minimaliste, Opacité & Haute Résolution** :
  - Pilule verticale ultra-compacte sans bordure (forme un **cercle parfait** avec 1 seul appareil sans `%`), fond quasi invisible hors survol.
  - **Tooltip flottant au survol** : Affiche le nom exact, le `%`, et une **2e ligne `G:XX%  D:XX%  B:XX%`** (avec couleur et éclair individuel par écouteur/boîtier) pour les AirPods, Beats et Galaxy Buds.
  - **Slider d'opacité temps réel (`0.00` → `1.00`)** : Réglage précis dans les paramètres avec aperçu direct sur l'overlay et le panneau du slider (molette, glisser-déposer ou flèches), sauvegardé dans `config.toml`.
  - **Taille visuelle constante sur tous les écrans (1080p, 1440p, 4K, HiDPI)** : Rendu SDF vectoriel redessiné nativement à l'échelle DPI/résolution de chaque écran, avec adaptation en direct lors du passage d'un écran à un autre.
  - **Animation de charge** : Éclair vectoriel (`⚡`) et anneau lumineux animé uniquement lorsqu'un appareil est en charge (`0 % CPU` au repos).
  - **Poignée `⠿ ⚙️` au survol** : Clic pour ouvrir les paramètres, glisser-déposer pour déplacer librement l'overlay, et mode verrouillage *click-through*.
  - **Raccourci clavier global `Ctrl+Alt+B`** *(Windows)* & **vérificateur de mises à jour intégré** (`WinHttp`).

### 🇬🇧 In English
- **Zero-Bloat Footprint**: Pure **Rust** with an embedded sub-pixel SDF vector rasterizer — **no WebView, Electron, GTK, or Qt**. **~2 MB RAM**, **0% CPU** at idle, single portable binary.
- **Cross-Platform Native Overlays**:
  - **Windows 10/11**: Win32 `UpdateLayeredWindow`, per-monitor DPI v2 & resolution scaling, system tray menu, global `Ctrl+Alt+B` toggle, and built-in GitHub update checker.
  - **Linux**:
    - **GNOME (Fedora, Ubuntu, Debian)** : Native **GNOME Shell 45+ extension** (Top Bar indicator + toggleable floating pill overlay, installed in one step via `./bluepill-linux-x64 --install-gnome` or auto-installed on launch).
    - **Wayland (`zwlr_layer_shell_v1`)**: KDE Plasma 6, Hyprland, Sway, Cosmic, Niri, Wayfire & SteamOS/Bazzite desktop.
    - **X11 (`x11rb` ARGB + `RandR` + `XShape`)**: Xorg desktops & fallback (`--x11` to force X11).
- **Broad Multi-Brand Wireless Support**: OS Bluetooth (`DEVPKEY_Bluetooth_Battery` / BLE GATT / Linux `power_supply` & UPower), **Apple AirPods & Beats** (L/R/Case), **Samsung Galaxy Buds** RFCOMM (L/R/Case), **Logitech HID++ 2.0**, **SteelSeries** headsets & Aerox/Prime/Rival wireless mice, **Corsair**, **HyperX**, **Razer**, and **Sony DualSense / DualShock 4**.
- **Live Opacity Slider (`0.00`–`1.00`) & HiDPI Scaling**: Consistent visual size across 1080p, 1440p, ultrawide, and 4K monitors, with real-time opacity adjustment and hover breakdown (`G / D / B`) for earbuds.

---

## 🖥️ Usage / Utilisation

### Windows
1. **Lancer l'overlay** : Double-clique sur `bluepill.exe`. Une pilule translucide s'affiche en haut à droite ainsi qu'une icône **BluePill** dans la zone de notification (System Tray).
2. **Déplacer & régler** : Survole la pilule pour faire apparaître la petite poignée **`⠿ ⚙️`** en bas :
   - **Glisser-déposer** : déplace librement la pilule sur n'importe quel écran (la taille s'adapte automatiquement à la résolution/DPI de l'écran).
   - **Cliquer** (ou clic droit sur l'icône System Tray) : ouvre le menu persistant (activer/désactiver chaque appareil, changer d'écran, choisir un coin, **🎚️ Opacité `0.00..1.00`**, mode jeu/plein écran, verrouillage *click-through*, démarrage automatique, vérification des mises à jour).
3. **Mise à jour & Diagnostic CLI** :
   ```powershell
   .\bluepill.exe --update   # Télécharge et remplace bluepill.exe automatiquement
   .\bluepill.exe --diag     # Affiche les périphériques détectés et la trace HID / BLE / RFCOMM
   ```
   *(Le bouton **Vérifier les mises à jour** du System Tray télécharge, remplace et relance aussi l'overlay automatiquement.)*

### Linux (GNOME, Wayland `wlr-layer-shell` & X11)
1. **Sur GNOME (Fedora Workstation, Ubuntu...)** :
   - Lance `./bluepill-linux-x64 --install-gnome` (ou simplement `./bluepill-linux-x64`).
   - L'exécutable installe le binaire dans `~/.local/bin/bluepill`, l'extension native dans `~/.local/share/gnome-shell/extensions/bluepill@bluepill.app/` et propose d'installer les règles USB `99-bluepill.rules`.
   - **Déconnecte-toi / reconnecte-toi une fois** à ta session GNOME Wayland : tu obtiens l'indicateur natif dans la barre supérieure **et** la pilule flottante en overlay (activables/désactivables indépendamment dans le menu de l'icône).
2. **Sur KDE Plasma, Hyprland, Sway, X11** : `./bluepill-linux-x64` (détecte automatiquement Wayland `wlr-layer-shell` et bascule sur X11 sinon ; `--x11` force X11).
3. **Réglages** : Fais un **clic droit** sur la pilule (ou clique sur la poignée **`⠿ ⚙️`** ou l'indicateur GNOME) pour ouvrir le panneau de réglages (opacité `0.00..1.00`, choix du coin, affichage `%`, appareils hors-ligne, actualisation, mise à jour).
   - La configuration est enregistrée dans `~/.config/bluepill/config.toml`.
   - Sur GNOME et X11, tu peux aussi glisser-déposer la pilule librement à l'écran.
4. **Mise à jour & Diagnostic CLI** :
   ```bash
   ~/.local/bin/bluepill --update   # Télécharge et installe la dernière version
   ./bluepill-linux-x64 --diag      # Diagnostic détaillé
   ```

---

## 🛠️ Build from Source / Compiler depuis les sources

### Prérequis
- Windows 10/11 ou Linux x64
- [Rust (`rustup`)](https://rustup.rs/)

### Compilation Release optimisée
```bash
git clone https://github.com/NicolasDebeurme/BluePill.git
cd BluePill
cargo test
cargo build --release
```
L'exécutable portable se trouve dans `target/release/bluepill.exe` (Windows) ou `target/release/bluepill` (Linux).

---

## 📂 Project Architecture

```text
BluePill/
├── Cargo.toml
├── CHANGELOG.md
├── packaging/linux/
│   └── 99-bluepill.rules    # udev rules for non-root /dev/hidraw* access on Linux
├── src/
│   ├── main.rs              # Entry point & --diag CLI mode (with AttachConsole on Windows)
│   ├── config.rs            # config.toml & autostart (Windows Registry / Linux XDG .desktop)
│   ├── tray.rs              # Windows HICON tray, per-monitor DPI/resolution & popup menu
│   ├── updater.rs           # Windows native WinHttp GitHub Releases update checker
│   ├── bt/
│   │   ├── mod.rs           # Unified device aggregator, EarbudBattery (G/D/B) & classifier
│   │   ├── hidio.rs         # Cross-platform HID I/O (Win32 Overlapped + Linux hidraw/rdesc)
│   │   ├── hidpp.rs         # Logitech HID++ 2.0 (Lightspeed / Unifying / Bolt, parallel slots)
│   │   ├── hid_brands.rs    # SteelSeries (headsets + mice), Corsair, HyperX, Razer, Sony
│   │   ├── galaxy_buds.rs   # Samsung Galaxy Buds RFCOMM/SPP (WinRT + Linux AF_BLUETOOTH)
│   │   ├── airpods.rs       # Windows passive BLE watcher for Apple AirPods & Beats
│   │   ├── pnp.rs           # Windows SetupAPI DEVPKEY_Bluetooth_Battery scanner
│   │   ├── ble.rs           # Windows WinRT BLE GATT Battery Service (0x180F) fallback
│   │   └── linux_power.rs   # Linux /sys/class/power_supply/* + UPower (BlueZ) scanner
│   └── ui/
│       ├── mod.rs           # OS frontend dispatcher
│       ├── renderer.rs      # Pure-Rust DPI-scaled SDF vector engine (pill, tooltip, slider)
│       ├── windows.rs       # Windows UpdateLayeredWindow overlay, tooltip & opacity slider
│       └── linux/
│           ├── mod.rs       # Linux shared state & Wayland -> X11 auto-fallback
│           ├── wayland.rs   # Native Wayland zwlr_layer_shell_v1 + memfd SHM backend
│           └── x11.rs       # Native X11 x11rb (32-bit ARGB, RandR, XShape) backend
└── .github/workflows/
    └── release.yml          # Automated Windows + Linux builds & changelog GitHub Releases
```

## 📜 License
MIT License.
