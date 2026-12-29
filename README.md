<p align="center">
  <img src="platform-win/assets/logo.png" width="112" height="112" alt="WallEngine robot">
</p>

<h1 align="center">WallEngine</h1>

<p align="center">
  Live video and shader wallpapers for Windows 11
</p>

<p align="center">
  <strong><a href="https://github.com/ShreyazNeu/WallEngine/releases/download/v1.2.0/WallEngine-Setup.exe">Download WallEngine</a></strong>
  · <a href="https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.2.0">Release notes and checksums</a>
  · <a href="#quick-start">Quick start</a>
  · <a href="#troubleshooting">Troubleshooting</a>
</p>

![WallEngine showing Aurora, display selection, frame limit and render scale in dark mode](docs/wallengine.png)

Choose a video or the built-in Aurora shader, adjust each display, then close the window. The wallpaper keeps playing in the background. Click the robot in the system tray to reopen the manager.

## New in 1.2.0

The redesigned manager pairs monochrome controls with clearer navigation, short switch animations and more readable status messages. Compact windows have better spacing, and you can hover over long titles to see the full name. The wallpaper engine and playback settings are unchanged.

<details>
<summary>See Settings in light mode</summary>

![Light settings panel with appearance, wallpaper folder, startup and video decoding controls](docs/settings-light.png)

Choose **Settings → Appearance** to switch themes. WallEngine saves the theme immediately. Use **Apply changes** for playback and startup preferences.

</details>

## Features

| | What you can do |
| --- | --- |
| **Wallpapers** | Run single-pass HLSL shaders or loop local MP4, WebM and MKV files with hardware-first video decoding. |
| **Displays** | Assign projects per monitor and adjust frame limits, render scale and video fit. |
| **Automatic pause** | Pause for fullscreen apps, screen lock, display sleep and battery saver. |
| **Library** | Browse a local folder, import projects and return to any of your ten most recent selections. |
| **Appearance** | Switch between light and dark mode. The settings window runs separately from the wallpaper host. |

## Requirements

- Windows 11 24H2 or later, x64, build 26100 or newer
- A Direct3D 11 graphics device
- An internet connection during setup for the verified [libmpv runtime](https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210)

Setup installs for your Windows account without administrator permission. The installer is unsigned.

## Quick start

1. **Exit any running copy** with **Ctrl + Alt + Q**. Setup preserves your settings. Older portable folders stay in place.
2. **[Download WallEngine Setup.exe](https://github.com/ShreyazNeu/WallEngine/releases/download/v1.2.0/WallEngine-Setup.exe)** and run it. Setup verifies the video archive and DLL automatically.
3. **Open WallEngine** from your desktop or Start menu. Both shortcuts open `WallEngine.exe`, which starts `WallEngine.Host.exe` for playback.
4. Try Aurora or import `examples\Tide\project.json` from the installation folder in **Library → Import project**.

The install folder is `%LOCALAPPDATA%\Programs\WallEngine\App`. Only the host starts at sign-in by default. To change that, open **Settings → Startup** and apply your preference.

### Play a video

Choose **Wallpaper → Open video → Apply changes**. For a folder of videos, use **Library → Choose folder**. Select **Refresh** after adding files. Only open trusted media and shader projects.

### What happens when another window covers the desktop?

WallEngine pauses video immediately. **Paused · ready** means the decoder stays available for up to five seconds so you can return quickly. After that, WallEngine releases the decoder and keeps a still image while the desktop is covered. Returning after a longer pause can take a moment.

The manager refreshes its status and the host’s private RAM reading automatically. Windows may take a few seconds to release memory. Use **Refresh status** to request a new reading at any time.

## Everyday controls

| Action | Control |
| --- | --- |
| Pause or resume | **Ctrl + Alt + P** |
| Exit and restore your Windows wallpaper | **Ctrl + Alt + Q** |
| Change settings for one monitor | **Displays → Edit output**, then clear **Use global settings** |
| Reuse a wallpaper | **Recent → Select → Apply changes** |
| Change the color theme | **Settings → Appearance** |

## Troubleshooting

**The manager is closed.** Click the tray icon or open `WallEngine.exe` again. The desktop shortcut reopens the same manager.

**A video will not play.** Check that `libmpv-2.dll` is next to the host. Hardware decoding depends on the codec and GPU. You can enable software fallback under **Settings → Video decoding** at the cost of higher CPU and battery use.

**The desktop looks wrong after a display change.** Exit from the tray and reopen the app. WallEngine relies on undocumented Explorer behavior to attach behind the icons. Mixed-DPI configurations and Explorer recovery remain experimental. Keep a static picture available in Windows Personalization.

**Removing WallEngine.** Exit from the tray, then use **Windows Settings → Apps → Installed apps → WallEngine → Uninstall**. Settings and imported assets remain in `%LOCALAPPDATA%\WallEngine`.

## Build from source

Use stable Rust with the x64 MSVC toolchain, Visual Studio C++ Build Tools and the Windows SDK. If your SDK is outside the standard installation path, set `FXC` and `WALLENGINE_RC` to the paths of `fxc.exe` and `rc.exe`. Run from the repository root.

```powershell
cargo build --release --workspace --locked
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Open `target/release/wallengine.exe`. Cargo builds the background process as `wallengine-host.exe`. Setup installs it as `WallEngine.Host.exe`. For a source build, use [Install-Video.ps1](tools/Install-Video.ps1) with PowerShell 7 to add video support directly to the build folder.

To package the release, install Inno Setup 7.1.1, put `ISCC.exe` on PATH and run `./tools/Build-Setup.ps1` in PowerShell 7. The output is `target/setup/WallEngine Setup.exe`.

## Contributing

Read the [contribution guide](CONTRIBUTING.md) before opening a pull request. [Report a bug](https://github.com/ShreyazNeu/WallEngine/issues) with your Windows build, display configuration and steps to reproduce it. Follow the [security policy](SECURITY.md) for sensitive reports.

## License

WallEngine is available under [GPL-3.0-only](LICENSE). See the [third-party notices](THIRD-PARTY-NOTICES.txt), [Montserrat license](settings/assets/montserrat-OFL.txt) and [DM Sans license](settings/assets/dmsans-OFL.txt). Setup fetches libmpv directly from the upstream project.
