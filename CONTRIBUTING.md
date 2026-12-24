# Contributing

Use the [build instructions](README.md#build-from-source) and start from main. Open a focused pull request with a short explanation and the checks you ran. Include before and after screenshots for interface changes.

Keep platform calls in platform-win and test policy in core. Explain new dependencies and document the safety invariant at every unsafe block. Keep the host event-driven. Exercise desktop changes in a disposable Windows profile.

For a bug report, give the Windows build, GPU and driver, monitor layout, scaling and reproduction steps. For playback, include codec, dimensions, frame rate and whether the issue survives pause and resume. Remove personal paths and device IDs. Only attach media you may share.
