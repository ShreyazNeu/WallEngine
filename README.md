<p align="center">
  <img src="platform-win/assets/logo.png" width="112" height="112" alt="WallEngine robot">
</p>

<h1 align="center">WallEngine</h1>

<p align="center">
  Lightweight Native Wallpaper Engine
</p>

<p align="center">
  <strong><a href="https://github.com/ShreyazNeu/WallEngine/releases/download/v1.0.1/WallEngine-1.0.1-windows-x64.zip">Download v1.0.1 for Windows x64</a></strong>
  · <a href="https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.0.1">Release notes and checksums</a>
  · <a href="#quick-start">Quick start</a>
  · <a href="#troubleshooting">Troubleshooting</a>
</p>

![WallEngine showing Aurora, display selection, frame limit and render scale in dark mode](docs/wallengine.png)

Start with the built-in Aurora shader, then close the manager. The wallpaper keeps running in the tray. Open the manager again by clicking the robot icon.

## Features

| | What you can do |
| --- | --- |
| **Wallpapers** | Run single-pass HLSL shaders or loop local MP4, WebM and MKV files with optional video support. |
| **Displays** | Assign projects per monitor and adjust frame limits, render scale and video fit. |
| **Automatic pause** | Pause for fullscreen apps, screen lock, display sleep and battery saver. |
| **Library** | Browse a local folder, import projects and return to any of your ten most recent selections. |
| **Appearance** | Switch between light and dark mode. The settings window runs separately from the wallpaper host. |

## Requirements

- Windows 11 24H2 or later, x64, build 26100 or newer
- A Direct3D 11 graphics device
- For video setup, PowerShell 7, Windows tar and an internet connection to download libmpv

The app is portable and runs under your Windows account. No administrator access is required. The executables are unsigned.

## Quick start

1. **Download the [Windows x64 ZIP](https://github.com/ShreyazNeu/WallEngine/releases/download/v1.0.1/WallEngine-1.0.1-windows-x64.zip).** Choose the portable package on the release page. The GitHub source archives are for developers.
2. **Extract the entire folder** to a permanent location you can write to. Keep `WallEngine.exe` and `WallEngine.Host.exe` together.
3. **Open `WallEngine.exe`.** It starts `WallEngine.Host.exe` automatically. On first launch, Aurora appears behind your icons and the manager opens. No video download is needed for shaders.
4. **Try another wallpaper.** In **Library → Import project**, open [examples/Tide/project.json](examples/Tide/project.json) from the extracted folder. Select **Apply changes**.

**Upgrading from v1.0.0 or earlier?** Exit the old copy from the tray with **Ctrl + Alt + Q** before opening the new folder. Replace any pinned shortcuts with `WallEngine.exe`. Your saved settings stay in place. For video, copy your existing `libmpv-2.dll` into the new folder or run the setup below.

Only the background host starts at sign-in by default. To change that, open **Settings → Startup**, clear **Start WallEngine when I sign in** and apply the change.

### Play a video

Exit WallEngine from the tray. In the extracted folder, open PowerShell 7 and run this once.

```powershell
./tools/Install-Video.ps1
```

The [setup script](tools/Install-Video.ps1) downloads a pinned [libmpv build](https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210), verifies both the archive and DLL hashes, and places `libmpv-2.dll` beside the host.

Restart WallEngine and choose **Wallpaper → Open video → Apply changes**. For a folder of videos, use **Library → Choose folder**. Select **Refresh** after adding files. Only open trusted media and shader projects.

## Everyday controls

| Action | Control |
| --- | --- |
| Pause or resume | **Ctrl + Alt + P** |
| Exit and restore your Windows wallpaper | **Ctrl + Alt + Q** |
| Change settings for one monitor | **Displays → Edit output**, then clear **Use global settings** |
| Reuse a wallpaper | **Recent → Select → Apply changes** |
| Change the color theme | **Settings → Appearance** |

## Troubleshooting

**The manager is closed.** Click the tray icon or open `WallEngine.exe` again. If you downloaded individual files, put both EXEs from the same release in one folder.

**A video will not play.** Check that `libmpv-2.dll` is next to the host. Hardware decoding depends on the codec and GPU. You can enable software fallback under **Settings → Video decoding** at the cost of higher CPU and battery use.

**The desktop looks wrong after a display change.** Exit from the tray and reopen the app. WallEngine relies on undocumented Explorer behavior to attach behind the icons. Mixed-DPI configurations and Explorer recovery remain experimental. Keep a static picture available in Windows Personalization.

**Moving or removing WallEngine.** Disable startup, apply the change and exit from the tray before moving or deleting the folder. Settings and imported assets remain in `%LOCALAPPDATA%\WallEngine`.

## Build from source

Use stable Rust with the x64 MSVC toolchain, Visual Studio C++ Build Tools and the Windows SDK. If your SDK is outside the standard installation path, set `FXC` and `WALLENGINE_RC` to the paths of `fxc.exe` and `rc.exe`. Run from the repository root.

```powershell
cargo build --release --workspace --locked
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Open `target/release/wallengine.exe`. Cargo builds the background process as `wallengine-host.exe`. The portable package ships it as `WallEngine.Host.exe`. The optional video setup script also works from the repository root after a standard release build.

## Contributing

Read the [contribution guide](CONTRIBUTING.md) before opening a pull request. [Report a bug](https://github.com/ShreyazNeu/WallEngine/issues) with your Windows build, display configuration and steps to reproduce it. Follow the [security policy](SECURITY.md) for sensitive reports.

## License

WallEngine is available under [GPL-3.0-only](LICENSE). See the [third-party notices](THIRD-PARTY-NOTICES.txt), [Montserrat license](settings/assets/montserrat-OFL.txt) and [DM Sans license](settings/assets/dmsans-OFL.txt). The optional libmpv runtime is distributed separately.
