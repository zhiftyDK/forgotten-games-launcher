## Forgotten Games Launcher

A simple launcher for old CD games on Windows 10 and 11. Insert a disc or mount an ISO, and the launcher finds the game, installs it and starts it with the fixes it needs.

![Forgotten Games Launcher](r2.png)

Download Latest: [https://github.com/zhiftyDK/forgotten-games-launcher/releases/latest](https://github.com/zhiftyDK/forgotten-games-launcher/releases/latest)

The launcher does <strong>not</strong> include any games. You need your own disc or ISO.

#### Supported games:

| Game | Fullscreen options |
|---|---|
| Pixeline - Hotel Skrottenborg | Aspect, Stretch, Native |
| Pixeline - i Pixieland | Native |
| Pixeline - Magi i Pixieland | Native |
| Pixeline - Vikingerne: Kongekampen | Native |
| Pixeline - Drager over Pixieland | Native |

#### How to use:

1. Insert the game disc, or double click the ISO file to mount it.
2. Click <strong>Install</strong> on the game.
3. Click <strong>Play</strong>. Keep the disc inserted while you play.

While a game is running, the launcher hides in the tray (the arrow menu next to the clock) and comes back when you close the game.

Some games ask about changing the resolution when they start. Click <strong>Yes</strong>.

#### Fixes:

- <strong>Copy protection fix:</strong> Uses [SafeDiscLoader2](https://github.com/nckstwrt/SafeDiscLoader2) so the disc check works on modern Windows. SafeDisc 2 is not supported.
- <strong>Fullscreen:</strong> Uses the [GDI Scaling Patch](https://github.com/zhiftyDK/gdi-scaling-patch).

#### Compile source:

You need:

- [Node.js](https://nodejs.org/)
- [Rust](https://rustup.rs/)
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with <strong>Desktop development with C++</strong>
- WebView2 (already installed on Windows 11 and most Windows 10 computers)

The fixes are included in <strong>src-tauri/fixes</strong>:

```bash
src-tauri\fixes\
    version.dll                      <- From SafeDiscLoader2
    LICENSE-SafeDiscLoader2.txt      <- License for version.dll
    winmm-stretch.dll                <- From the GDI Scaling Patch
    winmm-aspect.dll                 <- From the GDI Scaling Patch
```

Run the launcher while developing:

```bash
npm install
npm run tauri dev
```

Build the installer:

```bash
npm run tauri build
```

The installer is placed in <strong>src-tauri/target/release/bundle</strong>.

#### License:

You can download and use the launcher, and build and change the source code for your own use. You may not distribute or sell the launcher or changed versions of it. See [LICENSE.txt](LICENSE.txt).

Third-party components have their own licenses. Game titles and cover art belong to their respective owners.

#### Credits:

- [SafeDiscLoader2](https://github.com/nckstwrt/SafeDiscLoader2) by nckstwrt, licensed under GPL-3.0. <strong>version.dll</strong> is unchanged, and its source code is available in that repository Release v1.3.
- [MinHook](https://github.com/TsudaKageyu/minhook), used by the Aspect patch