<picture>
  <source media="(prefers-color-scheme: dark)" srcset="logo-dark.svg">
  <img alt="Forgotten Games Launcher" src="logo-light.svg" height="64">
</picture>

A simple launcher for old CD games on Windows 10 and 11. Insert a disc or mount an ISO, and the launcher finds the game, installs it and starts it with the fixes it needs.

![Forgotten Games Launcher](r2.jpg)

Download Latest: [https://github.com/zhiftyDK/forgotten-games-launcher/releases/latest](https://github.com/zhiftyDK/forgotten-games-launcher/releases/latest)

The launcher does <strong>not</strong> include any games. You need your own disc or ISO.

#### How to use:

1. Insert the game disc, or double click the ISO file to mount it.
2. Click <strong>Install</strong>. The launcher looks for the installer on the disc, and you can choose another one.
3. When the installer is done, check the name and game file, pick a cover and click <strong>Save</strong>.
4. Click <strong>Play</strong>. Keep the disc inserted while you play. Some games also run without it, using <strong>Start anyway</strong>.

Some old discs have an installer that no longer runs on modern Windows. <strong>Install</strong> then copies the game to <strong>%LOCALAPPDATA%\Forgotten Games</strong> instead. This works when the game is not packed inside the installer.

If the game is already installed, the launcher tries to find it, and you can add it straight away. Only games on CD or DVD can be added.

While a game is running, the launcher hides in the tray (the arrow menu next to the clock) and comes back when you close the game.

Covers come from a Bing image search for the game's name, or from a picture file of your own.

#### Fixes:

All fixes are off by default and can be turned on for each game. A game's own files are kept as <strong>.backup</strong> and put back when a fix is turned off.

- <strong>Fullscreen (experimental):</strong> <strong>Scaling patch</strong> uses the [Fullscreen Patch](https://github.com/zhiftyDK/fullscreen-patch), which switches the screen to the game's resolution while it runs. Its settings are under the arrow. It will not work with every game.
- <strong>Copy protection fix:</strong> Uses [SafeDiscLoader2](https://github.com/nckstwrt/SafeDiscLoader2) so the disc check of some games works on modern Windows. SafeDisc 3 & higher is supported.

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
    fullscreen-patch.dll             <- winmm.dll from the Fullscreen Patch
    LICENSE-MinHook.txt              <- License for MinHook, used by the patch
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

- [SafeDiscLoader2](https://github.com/nckstwrt/SafeDiscLoader2) by nckstwrt, licensed under GPL-3.0. <strong>version.dll</strong> is a modified build of it that fixes a crash when closing some games. The source code is available at [zhiftyDK/SafeDiscLoader2](https://github.com/zhiftyDK/SafeDiscLoader2/tree/launcher-build).
- [MinHook](https://github.com/TsudaKageyu/minhook), used by the Fullscreen Patch
