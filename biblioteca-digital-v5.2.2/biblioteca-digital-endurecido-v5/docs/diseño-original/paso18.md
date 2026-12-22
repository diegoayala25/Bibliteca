Explica cómo empaquetar y compilar la aplicación con Tauri para Windows, macOS y Linux generando instaladores portables.

El empaquetado de una aplicación **Tauri** para generar ejecutables **portables** (sin necesidad de instalador) y paquetes distribubles en Windows, macOS y Linux se gestiona principalmente a través del archivo de configuración `tauri.conf.json` y el comando `tauri build`.

Dado que Tauri compila binarios nativos optimizados, la arquitectura genera automáticamente ejecutables independientes que empaquetan tanto el backend en Rust como el bundle estático del Frontend (React/Vue).

---

### 1. Configuración del Empaquetador (`tauri.conf.json`)

Dentro del archivo de configuración principal, se definen los metadatos de la aplicación y los tipos de empaquetado objetivo (*targets*):

```json
{
  "productName": "BibliotecaDigital",
  "version": "1.0.0",
  "identifier": "com.biblioteca.app",
  "build": {
    "beforeBuildCommand": "npm run build",
    "frontendDist": "../dist"
  },
  "app": {
    "withGlobalTauri": false,
    "security": {
      "csp": null
    }
  },
  "bundle": {
    "active": true,
    "targets": ["nsis", "appimage", "dmg"],
    "icon": [
      "icons/32x32.png",
      "icons/128x128.png",
      "icons/128x128@2x.png",
      "icons/icon.icns",
      "icons/icon.ico"
    ],
    "publisher": "TuNombre",
    "windows": {
      "certificateThumbprint": null,
      "digestAlgorithm": "sha256",
      "timestampUrl": "",
      "nsis": {
        "displayLanguageSelector": true,
        "installerIcon": "icons/icon.ico",
        "headerImage": "icons/header.bmp"
      }
    },
    "macOS": {
      "frameworks": [],
      "minimumSystemVersion": "10.13"
    },
    "linux": {
      "deb": {
        "depends": ["libwebkit2gtk-4.1-0", "libgtk-3-0"]
      }
    }
  }
}

```

---

### 2. Formatos Portables por Sistema Operativo

| Sistema Operativo | Formato Portable Recomendado | Ubicación del Resultado (`src-tauri/target/release/`) |
| --- | --- | --- |
| **Windows** | **Binario Único `.exe**` / NSIS Portable | `build/nsis/` o el binario directo en `target/release/BibliotecaDigital.exe` |
| **macOS** | **Paquete `.app**` en `.dmg` o `.zip` | `bundle/dmg/BibliotecaDigital_1.0.0_x64.dmg` |
| **Linux** | **`.AppImage`** (Ejecutable Autocontenido) | `bundle/appimage/BibliotecaDigital_1.0.0_amd64.AppImage` |

#### A. Generar Portable en Windows

En Windows, Tauri compila un ejecutable nativo `.exe` en `src-tauri/target/release/`.

* **Ejecutable Directo (Standalone Portable):** El propio binario `.exe` generado es $100\%$ portable: contiene el motor Rust y todos los assets del frontend embebidos dentro del ejecutable. Solo requiere que el sistema tenga instalado WebView2 (incluido por defecto en Windows 10 y 11).

#### B. Generar Portable en Linux (`.AppImage`)

El formato `.AppImage` empaqueta el binario y todas las librerías dinámicas necesarias en un único archivo ejecutable que funciona en cualquier distribución Linux (Ubuntu, Fedora, Arch, etc.) sin necesidad de instalación:

```bash
chmod +x BibliotecaDigital_1.0.0_amd64.AppImage
./BibliotecaDigital_1.0.0_amd64.AppImage

```

#### C. Generar Portable en macOS (`.app` / `.dmg`)

En macOS, el formato estándar `.app` es una carpeta ejecutable autogestionada. Se empaqueta en una imagen de disco `.dmg` desde la cual el usuario puede ejecutar la aplicación directamente o arrastrarla a su carpeta de Aplicaciones.

---

### 3. Comandos de Compilación Local

Para generar los ejecutables en tu máquina local, ejecuta los comandos correspondientes desde la raíz del proyecto:

```bash
# Usando NPM / Yarn / PNPM
npm run tauri build

# O usando el CLI de Cargo directamente en la carpeta src-tauri
cargo tauri build

```

Si deseas compilar **únicamente el ejecutable rápido sin empaquetar instaladores** (ideal para pruebas portables locales):

```bash
cargo build --release
# El ejecutable quedará disponible en: src-tauri/target/release/

```

---

### 4. Compilación Multiplataforma Automatizada (GitHub Actions CI/CD)

Dado que **no se puede compilar de forma nativa para macOS o Windows desde un entorno Linux** (debido a dependencias de WebView nativas y toolchains de C++), la mejor práctica para generar instaladores portables para todos los sistemas operativos es utilizar **GitHub Actions**.

Crea el archivo `.github/workflows/release.yml`:

```yaml
name: "Release Multiplataforma"

on:
  push:
    tags:
      - 'v*' # Se dispara al subir un tag como v1.0.0

jobs:
  publish-tauri:
    permissions:
      contents: write
    strategy:
      fail-fast: false
      matrix:
        include:
          - platform: 'macos-latest'
            args: '--target x86_64-apple-darwin'
          - platform: 'ubuntu-22.04'
            args: ''
          - platform: 'windows-latest'
            args: ''

    runs-on: ${{ matrix.platform }}

    steps:
      - name: Checkout del código
        uses: actions/checkout@v4

      - name: Instalación de Node.js
        uses: actions/setup-node@v4
        with:
          node-version: 20
          cache: 'npm'

      - name: Instalación de Toolchain de Rust
        uses: dtolnay/rust-toolchain@stable

      # Dependencias requeridas en Linux para Tauri
      - name: Instalación de dependencias de Linux
        if: matrix.platform == 'ubuntu-22.04'
        run: |
          sudo apt-get update
          sudo apt-get install -y libgtk-3-dev libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf

      - name: Instalación de dependencias del Frontend
        run: npm ci

      # Acción Oficial de Tauri para Compilar y Publicar la Release
      - name: Compilación y Release con Tauri Action
        uses: tauri-apps/tauri-action@v0
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
        with:
          tagName: ${{ github.ref_name }}
          releaseName: 'Biblioteca Digital v__VERSION__'
          releaseBody: 'Ver el historial de cambios en el repositorio.'
          releaseDraft: true
          prerelease: false
          args: ${{ matrix.args }}

```

---

### Resultado de la Distribución

Al publicar una versión con GitHub Actions, el flujo creará automáticamente un **GitHub Release** con los ejecutables portables listos para su descarga directa:

* `BibliotecaDigital_1.0.0_x64-setup.exe` *(Windows Setup)*
* `BibliotecaDigital_1.0.0_x64.exe` *(Windows Portable)*
* `BibliotecaDigital_1.0.0_amd64.AppImage` *(Linux Portable)*
* `BibliotecaDigital_1.0.0_x64.dmg` *(macOS App/DMG)*
