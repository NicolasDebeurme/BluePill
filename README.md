# 💊 BluePill — Zero-RAM Wireless & Bluetooth Battery HUD for Windows

> **Ultra-lightweight native Windows overlay (`< 5 MB RAM`, `0% CPU` idle, `< 500 KB` portable `.exe`)** displaying real-time battery levels for your Bluetooth and 2.4 GHz wireless peripherals (Headsets, Mice, Keyboards, Gamepads, Phones) with discrete vector pictograms.

## ⬇️ Download / Téléchargement direct

- **[Télécharger `bluepill.exe` (dernière version)](https://github.com/NicolasDebeurme/BluePill/releases/latest/download/bluepill.exe)** — Un seul fichier portable, aucune installation requise !
- *(Note Windows SmartScreen : comme le binaire open-source n'est pas signé par un certificat payant, Windows Defender peut afficher un avertissement au premier lancement. Clique sur **« Informations complémentaires » → « Exécuter quand même »**. Le `.exe` est compilé publiquement par GitHub Actions directement depuis ce code source.)*

---

## ✨ Features / Fonctionnalités

### 🇫🇷 En Français
- **Zéro RAM & Zéro CPU** : Écrit en **Rust pur** avec l'API Win32 (`UpdateLayeredWindow`) et un moteur de rendu vectoriel SDF (Signed Distance Field) intégré — **aucune WebView, aucun Electron, ni Direct2D/GDI+ lourd**. Consomme **~2 Mo de RAM** et **0% de CPU** au repos.
- **Compatibilité Multi-Marques Hybride (Bluetooth + Dongles 2.4 GHz + Manettes)** :
  1. **Windows PnP Bluetooth (`DEVPKEY_Bluetooth_Battery`) & WinRT BLE GATT (`0x180F`)** : Casques/écouteurs Bluetooth (Sony WH/WF, Bose, JBL, Sennheiser, AirPods, Beats), souris/claviers BLE (Keychron, Logitech MX BT, Apple Magic), manettes Xbox & smartphones.
  2. **Logitech HID++ 2.0 (Lightspeed / Unifying / Bolt)** : Casques (**PRO X Wireless**, G733, G535, G935) et récepteurs multi-appareils (slots `1..6` : **G Pro X Superlight**, G502, G305, G915, MX Master, MX Keys) sans G HUB.
  3. **SteelSeries Wireless (2.4 GHz HID)** : Arctis 1, 7, 7 2019, 7+, 7P, 7X, Pro, Nova 5 / 5X, Nova 7 / 7X / 7P (Gen 1 & Gen 2).
  4. **Corsair Wireless (2.4 GHz HID)** : Void, Void Pro, Void Elite, HS70 / HS70 Pro.
  5. **HyperX Wireless (2.4 GHz HID)** : Cloud Alpha Wireless, Cloud Flight.
  6. **Razer Wireless (2.4 GHz HID)** : Souris & claviers sans-fil Razer (Viper, DeathAdder, Basilisk, Orochi, Naga, BlackWidow).
  7. **Sony PlayStation (USB & Bluetooth HID)** : Manettes **PS5 DualSense / DualSense Edge** et **PS4 DualShock 4**.
- **Design Minimaliste, Tooltip & Animation de Charge** :
  - Pilule verticale ultra-compacte sans bordure (forme un **cercle parfait** avec 1 seul appareil sans `%`), fond quasi-invisible hors survol.
  - **Tooltip flottant au survol** : Passe ta souris sur n'importe quel icône pour voir son nom exact et son `%` de batterie (même en mode compact sans texte).
  - **Animation de charge** : Éclair vectoriel (`⚡`) et anneau lumineux animé uniquement lorsqu'un appareil est en charge (`0% CPU` au repos).
  - **Poignée `⠿ ⚙️` au survol uniquement** : Toute la pilule reste 100% *click-through* ; seule la petite poignée en bas capte la souris (**clic = ouvre les paramètres persistants**, **glisser = déplace l'overlay**, avec blocage intelligent aux bords d'écran).
  - **Raccourci clavier global `Ctrl+Alt+B`** : Affiche ou masque l'overlay instantanément depuis n'importe où (même en jeu).
  - **Vérificateur de mises à jour intégré** : Bouton `🌐 Vérifier les mises à jour` dans le menu pour rester sur la dernière release GitHub.

---

### 🇬🇧 In English
- **Zero-Bloat Footprint**: Pure **Rust** + native Win32 Layered Window with an embedded sub-pixel SDF vector rasterizer. **~2 MB RAM** usage, **0% CPU** at idle, single portable `.exe` (`< 500 KB`).
- **Triple-Engine Wireless Battery Detection**:
  1. **Windows PnP (`DEVPKEY_Bluetooth_Battery`)**: Standard Bluetooth Classic (HFP) & BLE devices.
  2. **Logitech HID++ 2.0 (2.4 GHz Lightspeed / Unifying USB Dongles)**: Direct vendor HID++ queries (`0x1004` Unified Battery, `0x1000` Battery Status, `0x1001` Voltage, `0x1F20` ADC Measurement for headsets like **Logitech G PRO X Wireless**).
  3. **WinRT BLE GATT Battery Service (`0x180F`)**: Fallback for Bluetooth Low Energy peripherals.
- **Per-Device Toggle Menu**: Right-click the System Tray icon to individually enable or disable any detected device (including smartphones) from the HUD overlay.
- **Gamer-Friendly Overlay**: Click-through (`WS_EX_TRANSPARENT`), hidden from `Alt+Tab`, with an optional *"Hide in Fullscreen / Game"* mode and *"Low Battery Only (< 25%)"* mode.

---

## 🖥️ Usage / Utilisation

1. **Lancer l'overlay** : Double-clique sur `bluepill.exe`. Une petite pilule translucide s'affiche en haut à droite de l'écran, ainsi qu'une icône **BluePill** dans la zone de notification (System Tray).
2. **Déplacer l'overlay à la souris (et d'un écran à l'autre)** :
   - Passe simplement ta souris sur la pilule (elle s'illumine d'un fin contour bleu) et **clique-glisse (clic gauche maintenu)** pour la déplacer librement où tu veux sur ton écran ou vers un second/troisième écran !
3. **Ouvrir le menu rapide directement depuis l'overlay** :
   - Clique sur le petit bouton **`⋮`** à droite de la pilule (ou fais un **clic droit** n'importe où sur la pilule, ou sur l'icône du System Tray) pour ouvrir le menu rapide :
     - **Activer / Désactiver des appareils** : Dans **`── Périphériques (Cliquer pour activer/désactiver) ──`**, coche ou décoche individuellement n'importe quel appareil (🎧 Casque, 🎮 Manette, 🖱️ Souris, ⌨️ Clavier, 📱 Téléphone).
     - **🖥️ Changer d'écran** : Bascule instantanément l'overlay sur n'importe lequel de tes écrans (`Écran 1 (Principal)`, `Écran 2`, etc.).
     - **📐 Position / Coin de l'écran** : Place l'overlay dans l'un des 4 coins de l'écran actif, ou garde ta position libre.
     - **🔒 Verrouiller (Click-through / Mode Jeu)** : Active cette option si tu veux que la pilule ignore totalement la souris et laisse passer les clics à travers elle pendant un jeu.
4. **Outil de diagnostic CLI** :
   ```powershell
   .\bluepill.exe --diag
   ```
   Affiche dans le terminal tous les périphériques sans-fil/Bluetooth détectés, leur niveau de batterie, leur statut de connexion et le protocole utilisé.

---

## 🛠️ Build from Source / Compiler depuis les sources

### Prérequis
- Windows 10 ou Windows 11
- [Rust (`rustup`)](https://rustup.rs/)

### Compilation Release optimisée
```powershell
git clone https://github.com/NicolasDebeurme/BluePill.git
cd BluePill
cargo build --release
```
L'exécutable portable se trouvera dans `target/release/bluepill.exe`.

---

## 📂 Project Architecture

```text
BluePill/
├── Cargo.toml
├── src/
│   ├── main.rs          # Entry point & --diag CLI mode
│   ├── config.rs        # Lightweight config.toml & Windows Startup registry
│   ├── tray.rs          # In-memory Tray Icon & Per-Device Context Menu
│   ├── bt/
│   │   ├── mod.rs       # Unified wireless device aggregator & smart classifier
│   │   ├── pnp.rs       # Windows SetupAPI DEVPKEY_Bluetooth_Battery scanner
│   │   ├── hidpp.rs     # Logitech HID++ 2.0 (Lightspeed 2.4GHz dongles & PRO X Headset)
│   │   └── ble.rs       # WinRT BLE GATT Battery Service (0x180F) fallback
│   └── ui/
│       ├── mod.rs       # Win32 Layered Window, click-through & event loop
│       └── renderer.rs  # Pure-Rust sub-pixel SDF vector graphics engine
└── .github/workflows/
    └── release.yml      # Automated GitHub Actions release pipeline
```

## 📜 License
MIT License.
