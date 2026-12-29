# Changelog

## [1.2.0](https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.2.0) — Monochrome · 2026-12-29

- Navigate the manager with labeled icons, high-contrast selection and subtle switch animations in both themes.
- Read long wallpaper titles on hover and distinguish paused and disabled displays.
- Keep editing during background status refreshes. Removing a display clears its selection while preserving pending edits.
- Improve compact layouts, scrollbars and error messages. Wallpaper playback is unchanged.

## [1.1.2](https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.1.2) — Suttle Polish · 2026-12-28

- Keep controls and dividers aligned in compact windows, including Output and Recent.
- Refresh the video preview when the first frame arrives at startup or after a wallpaper change.
- Restore the previous wallpaper selection if a newly applied default video fails before its first frame. Reopen WallEngine after the host exits.

## [1.1.1](https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.1.1) — 2026-12-27

- Keep a preview visible when switching wallpapers to avoid flashing the Windows background.
- Reuse the last video preview on startup and avoid redundant sign-in settings writes.
- Resume video quickly after brief window coverage and release the decoder after five seconds of continuous coverage.
- Refresh playback status and private RAM automatically without discarding unsaved edits.

## [1.1.0](https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.1.0) — 2026-12-25

- Install WallEngine and video support with one per-user Windows setup program.
- Open the manager from desktop and Start menu shortcuts.
- Remove the app through Windows Settings while keeping your wallpaper library and preferences.

## [1.0.1](https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.0.1) — 2026-12-24

- Open `WallEngine.exe` to launch the manager or bring it back to the front.
- `WallEngine.Host.exe` handles playback, the tray and silent sign-in. Closing the manager leaves playback running.
- If an older host is running, the launcher explains how to exit it before upgrading. Existing settings remain compatible.

## [1.0.0](https://github.com/ShreyazNeu/WallEngine/releases/tag/v1.0.0) — 2026-12-24

First published release of the WallEngine prototype for Windows 11 x64.

### Included

- Aurora and Tide shaders, local project import and optional hardware-decoded video playback.
- Per-display wallpaper selection, frame limits, scaling and automatic pause.
- Light and dark themes, folder browsing, recent wallpapers and tray controls.
- A portable Windows package with matching robot icons and version information on both executables.

### Known limitations

The binaries are unsigned. Desktop attachment relies on undocumented Explorer behavior. Mixed-DPI setups and recovery after Explorer restarts need broader testing. Video performance varies with the source and graphics hardware.
