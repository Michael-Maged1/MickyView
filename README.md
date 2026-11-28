<p align="center">
  <img src="assets/logo.svg" alt="MickyView Logo" width="96" height="96" />
</p>

<h1 align="center">MickyView</h1>

<p align="center">
  <strong>Free, fast, offline PSD, PSB, PDF &amp; AI thumbnail and preview provider for Windows Explorer — written in Rust.</strong>
  <br />
  <em>بديل مجاني وسريع لعرض مصغّرات ومعاينة ملفات PSD و PSB و PDF و AI مباشرة داخل مستكشف الملفات في ويندوز.</em>
</p>

<p align="center">
  <a href="https://github.com/Michael-Maged1/MickyView/releases/latest">
    <img src="https://img.shields.io/badge/Download_for_Windows-MickyViewSetup-E8935A?style=for-the-badge&logo=windows&logoColor=141414" alt="Download for Windows" />
  </a>
  &nbsp;
  <a href="https://github.com/Michael-Maged1/MickyView/releases/latest">
    <img src="https://img.shields.io/badge/Download_for_macOS-DMG-17428C?style=for-the-badge&logo=apple&logoColor=white" alt="Download for macOS" />
  </a>
</p>

<p align="center">
  <img src="assets/screenshot-manager.png" alt="MickyView Manager Screenshot" width="440" />
</p>

---

## Features / المميزات

- **PSD & PSB (Large Document Format)**:
  - Sub-5ms instant rendering via embedded **8BIM JPEG thumbnails** (Resources `1036`/`1033`).
  - Full flattened composite decoder supporting **8-bit, 16-bit, and 32-bit float** in **RGB/RGBA, Grayscale, and CMYK** with Lanczos3 scaling.
- **PDF & Adobe Illustrator (`.ai`)**:
  - Crisp page-1 rendering onto a white background via `pdfium`, cached in-process (`OnceLock`) for fast folder browsing.
- **Complete Windows Explorer Integration**:
  - **Thumbnails (`IThumbnailProvider`)** with clean borderless display (`TypeOverlay = ""`) and process isolation (`DisableProcessIsolation = 0`).
  - **Preview Pane (`IPreviewHandler`)** for large high-resolution previews directly inside Explorer.
  - **Hover InfoTips (`IQueryInfo`)** showing image dimensions, color mode, ICC status, or PDF page count.
- **Smart Installer & Uninstaller**:
  - Installs cleanly to `C:\Program Files\MickyView`, automatically replaces old versions cleanly, and includes a dark RTL Uninstaller accessible from Windows **Installed Apps**.
- **Built-in Auto-Updater**:
  - Automatically detects newer releases published on GitHub and downloads/launches the smart updater with one click.
- **Zero Telemetry**: Offline rendering, no tracking, open source (MIT).

---

## Download & Install / التنزيل والتثبيت

### Windows (10 / 11 — x64)
1. Download **`MickyViewSetup-vX.Y.Z.exe`** from the [**Latest Release**](https://github.com/Michael-Maged1/MickyView/releases/latest).
2. Run the installer and click **تثبيت الآن** (Install Now).
3. Open **MickyView** from the Start Menu or Desktop to toggle formats (`PSD`, `PSB`, `PDF`, `AI`), refresh Windows thumbnails, or drag-and-drop files for instant preview.
4. To uninstall completely, remove **MickyView** from **Windows Settings → Installed Apps**.

### macOS (Apple Silicon)
1. Download **`MickyView-macOS-vX.Y.Z.dmg`** from the [**Latest Release**](https://github.com/Michael-Maged1/MickyView/releases/latest).
2. Drag **MickyView.app** into **Applications**.

---

## Build from Source

### Prerequisites
- Rust (`x86_64-pc-windows-msvc` on Windows, or `aarch64-apple-darwin` on macOS)
- WebView2 Runtime (pre-installed on Windows 10/11)

### Windows Full Release Build
```powershell
cargo test -p mickyview-core
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```
Output: `installer\MickyViewSetup-v<version>.exe`

---

## Support MickyView / دعم البرنامج

If you find **MickyView** useful, you can support its ongoing development:
- **PayPal**: [paypal.me/MichaelMaged16](https://paypal.me/MichaelMaged16)
- **E-Wallet (Egypt)**: `01515034914`
