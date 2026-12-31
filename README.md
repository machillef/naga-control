# Naga Control

Naga Control 0.2.0 is a native [Blood](https://github.com/anomalyco/blood) desktop app for configuring a single Razer Naga V3 Pro on Windows or Linux without Synapse.

> **Tested on hardware so far: only reads over the 2.4 GHz receiver on Linux.**
> Writes, Bluetooth on both platforms and Windows device access still need verification with a real mouse on this Blood build.
>
> Tried it? [Open an issue](https://github.com/machillef/naga-control/issues/new) with your OS, connection type, app version and what worked or failed. Remove serial numbers, addresses and personal paths from any logs or screenshots. For security reports, follow [SECURITY.md](https://github.com/machillef/naga-control/blob/main/SECURITY.md).

![Sensitivity: five DPI stages with stage 3 active at 1600 DPI](docs/images/sensitivity.png)

*The [screenshots on GitHub](https://github.com/machillef/naga-control#screenshots) show the Linux app in `--demo` mode with a simulated mouse.*

## v0.1.0 vs. `main`

- **`v0.1.0` (tagged release):** The earlier Rust build for Windows Bluetooth LE only.
- **`main` (0.2.0):** Migrated to Blood (`src/*.blood`) for Windows and Linux, adding 2.4 GHz receiver support and the Power (sleep timer) tab. There is no tagged `0.2.0` release yet.

## Supported features and limits

On **Refresh**, the app tries the 2.4 GHz receiver (`1532:00E8`, HID interface `3`) first, then a paired Bluetooth LE mouse. Edits stay with the mouse and connection that loaded them. Wake the mouse and click **Refresh** after switching modes.

| Connection | Battery level | DPI and sleep timer | Lighting and buttons |
| --- | --- | --- | --- |
| 2.4 GHz receiver, Linux or Windows | Read | Edit | Edit |
| Bluetooth LE, Linux (BlueZ) | Read | Edit | Unavailable |
| Bluetooth LE, Windows | Read | Edit | Edit |

Linux uses BlueZ (`busctl` and `sd-bus`) to find a paired **Naga V3 Pro** or **Razer Naga V3 Pro**. Windows looks for `068E:00E9` over Bluetooth. The app keeps separate lighting presets for each connection.

## Download

- **Blood `main` builds (unsigned Windows x64):** Download the artifact named for the commit from a successful [CI run on `main`](https://github.com/machillef/naga-control/actions/workflows/ci.yml?query=branch%3Amain). Artifacts contain the ZIP and its SHA-256 file and expire after seven days.
- **Tagged releases (`v0.1.0`, Rust/BLE-only):** Download the Windows x64 ZIP and matching SHA-256 file from [GitHub Releases](https://github.com/machillef/naga-control/releases/latest).

Extract the Actions artifact first. Compare the hash of the app ZIP with its `.sha256` file before unpacking the app:

```powershell
Get-FileHash .\naga-control-windows-x64.zip -Algorithm SHA256
Get-Content .\naga-control-windows-x64.zip.sha256
```

For `v0.1.0`, use the versioned filenames from the release. Run `naga-control.exe --demo` from the extracted Blood build to try the controls without touching your mouse. Omit `--demo` to connect.

## Screenshots

![Lighting: the wheel is selected for a static color and brightness adjustment](docs/images/lighting.png)

![Buttons: top and side plate mappings, with the immediate presets below](docs/images/buttons.png)

![Power: 84% battery and a five-minute sleep timer](docs/images/power.png)

## Using the app and safety notes

> **Two presets write immediately:** **Forward / Back** remaps the two top DPI buttons and **Restore DPI up / down** restores their factory actions. Neither waits for **Apply mapping**. A disconnect can leave just one button changed. If a write fails, refresh and check the mouse before retrying. There is no automatic retry or rollback.

Run one instance at a time and close other mouse configuration tools first. The app refreshes once a minute when there are no pending edits. **Refresh** and closing the window ask before discarding edits. After a disconnect, **Try again** and automatic retries keep drafts if the mouse and original settings still match. A conflict pauses retries. Reconnect the original mouse and click **Try again**, or use **Refresh** to discard drafts.

- **Sensitivity:** Up to five stages, 100–50,000 DPI. **Active** marks the mouse's current stage; **Next** marks the stage that becomes active on **Apply DPI**. Highlighted numbers mark unsaved edits. Open **X / Y axes** and toggle **Linked** for separate X and Y values. Applying writes all edited stages together.
- **Power:** Sleep timer from 1 to 15 minutes of inactivity. **Apply timer** checks the current value before writing and reads it back to verify.
- **Lighting:** Select the wheel, logo or side panel. A dot marks each edited zone. **Apply lighting** writes the selected zone. Off, Spectrum and Wave can affect the other zones too. Effects can reset after sleep or power loss. Use **Load saved** to preview a preset, then **Apply lighting** to restore it. Connecting never replays presets.
- **Buttons:** Remap the top buttons (Front, Rear, Wheel), 2-side, 12-side, and 6-side plates to mouse actions (Back, Forward, DPI up, DPI down, Middle click) or keyboard shortcuts (`A–Z`, `0–9`, common navigation/punctuation keys, `F1–F12`, with `Ctrl`, `Shift`, `Alt`).
  - Individual changes require **Apply mapping**. Both **Live** and **Stored** values are shown and verified before and after writing. If they differ and the live action is known, **Use live action for both** stages it for **Apply mapping**. **Undo last change** restores both previous values for the last individual remap in the session on the same mouse and slot.
- **Performance:** Shows last-operation configuration timings in milliseconds (not pointer latency or polling rate). **Copy trace** copies the trace to the clipboard.
- **Scaling:** Follows display scaling. Use `Ctrl`+`+` / `Ctrl`+`-` to zoom (80%–150%) and `Ctrl`+`0` to reset.

### Local lighting presets

After verifying a lighting change, the app saves the preset per mouse and zone in `%LOCALAPPDATA%\NagaControl` on Windows or `$XDG_DATA_HOME/NagaControl` (default `~/.local/share/NagaControl`) on Linux. It saves Off, Static, Spectrum and Wave. Wave presets include direction and speed. Older five-byte files use the original defaults.

If another zone fails to load, the verified preset still gets saved. **Retry local saves** retries pending files from any tab without sending mouse commands. Until the save succeeds, **Load saved** may show an older preset. Closing during a write waits for verification and saving. If saving fails, retry or explicitly discard the pending saves.

## Build and run

Requires **Blood 0.0.28** on x86-64. Keep the toolchain outside the source directory. All app logic, UI, and protocol code live in `src/*.blood`; native OS libraries provide graphics, Bluetooth, and HID access. Run from the repo root or keep `assets/` next to the binary. Pass `--demo` for an in-memory simulated mouse (skips preset files).

### Windows

Use an x64 Visual Studio developer PowerShell with the Windows SDK and LLVM. Extract [HIDAPI 0.16.0](https://github.com/libusb/hidapi/releases/tag/hidapi-0.16.0) (`hidapi-win.zip`) outside this repo and set `HIDAPI_ROOT` to the folder containing `x64`. See the [CI workflow](https://github.com/machillef/naga-control/blob/main/.github/workflows/ci.yml) for checksums and SDK discovery.

```powershell
$env:LIB = "$env:HIDAPI_ROOT\x64;$env:LIB"
$env:PATH = "$env:HIDAPI_ROOT\x64;$env:PATH"
$env:BLOOD_CC = "C:\Program Files\LLVM\bin\clang.exe"
$env:BLOOD_TEST_COHORT = "0"
blood pkg fetch
blood build --frozen -o naga-control.exe
.\naga-control.exe --demo
```

### Linux and Omarchy

Install Clang 19+, LLD, HIDAPI (`hidraw`), `libsystemd`, Vulkan, and the [Blood 0.0.28 UI Linux dependencies](https://github.com/anomalyco/blood/tree/v0.0.28/pkg/ui) (including `wgpu-native` v29.0.1.1, FreeType, Fontconfig, HarfBuzz, XCB, xkbcommon, Wayland headers, and D-Bus). See the [CI workflow](https://github.com/machillef/naga-control/blob/main/.github/workflows/ci.yml) for the Ubuntu package list and `wgpu-native` checksum. For Bluetooth, pair and connect with BlueZ first. The UI uses Inter if installed.

```sh
blood pkg fetch
blood build --frozen -o naga-control
./naga-control --demo
```

If receiver access is denied on a systemd desktop, add `/etc/udev/rules.d/70-naga-control.rules`:

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1532", ATTRS{idProduct}=="00e8", ENV{.NAGA_RECEIVER}="1"
SUBSYSTEM=="hidraw", ENV{.NAGA_RECEIVER}=="1", ATTRS{bInterfaceNumber}=="03", TAG+="uaccess"
```

Reload with `sudo udevadm control --reload-rules`, reconnect the receiver, and run the app as your desktop user.

**Linux options:** Outside `--demo`, the app follows Omarchy theme colors (`colors.toml` under `$XDG_STATE_HOME/omarchy/current/theme/` or `$XDG_CONFIG_HOME/omarchy/current/theme/`). Override colors with `~/.config/naga-control/theme.toml` (add `follow_omarchy = true` to layer overrides on top of Omarchy). Flags: `--light`, `--no-omarchy-theme`, `--omarchy-theme` (also enables sync in `--demo`), and `--reduced-motion` (otherwise Linux reads GNOME `enable-animations` outside `--demo`). If the native Wayland window freezes on Omarchy, run:

```sh
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET ./naga-control
```

## Verification and read-only traces

These checks need no hardware (on Windows, keep `BLOOD_TEST_COHORT=0` and run `.\naga-control.exe`):

```sh
blood lint --frozen
blood test --frozen
./naga-control --demo --inspect
./naga-control --demo --headless-render screenshots/dark
./naga-control --demo --light --width 620 --height 650 --headless-render screenshots/light
./naga-control --demo --motion-trace
```

Tests cover simulated BLE exchanges, stale settings, write verification, connection failures, and headless UI checks. `--motion-trace` samples encoded geometry every 8,333,333 ns. `--demo --live-check` checks worker startup, reports host frame intervals, and waits for five idle seconds.

To package a Windows x64 ZIP after building, set `BLOOD_ROOT` (containing `LICENSE`) and put `LICENSE-bsd.txt` at the root of `HIDAPI_ROOT`, then run with Python 3.11+:

```powershell
python -I .github/package.py
```

This checks architecture and rejects embedded local build paths, bundles `hidapi.dll`, images, `README.md`, and notices, and writes `dist/naga-control-windows-x64.zip` plus its `.sha256` file.

For a **read-only** hardware trace, close the app and run from the repo or extracted ZIP folder:

```powershell
$trace = Start-Process -FilePath .\naga-control.exe -ArgumentList '--trace' -Wait -PassThru
if ($trace.ExitCode -notin 0, 1) { throw "No fresh trace. Exit code $($trace.ExitCode)" }
Get-Content -LiteralPath .\naga-trace.txt
```

On Linux, run `./naga-control --trace`. Exit code `0` means reads succeeded; `1` means a read failed (diagnostics are in `naga-trace.txt`); `2` means writing `naga-trace.txt` failed (an older file may remain) or arguments were invalid.

Bluetooth jobs enforce a 15-second total deadline (3 seconds per exchange), but a blocking native call on Windows can outlast it. After a write timeout, the outcome is unknown; cancellation cannot guarantee the write stopped. Wait for the mouse to reconnect and re-read values before editing again. Review traces and screenshots for personal data before sharing.

## Credits and licensing

- **Project code:** Copyright (c) 2026 machillef. Licensed under the [MIT License](LICENSE).
- **Bluetooth protocol reference:** [OpenSnek BLE protocol docs](https://github.com/gh123man/OpenSnek/blob/main/docs/protocol/BLE_PROTOCOL.md) and [Naga V3 Pro captures](https://github.com/gh123man/OpenSnek/tree/main/captures/ble/2026-10-18-naga-v3-pro/follow-up) ([Apache-2.0](https://github.com/gh123man/OpenSnek/blob/main/LICENSE)).
- **Fonts:** [Inter](assets/Inter-OFL.txt) and [JetBrains Mono](assets/JetBrainsMono-OFL.txt), both under the SIL Open Font License 1.1. Keep both notices when redistributing builds.
- **Dependencies:** Blood and HIDAPI keep their own licenses (bundled under `notices/` in the Windows ZIP).
- **Artwork:** The mouse illustrations in `assets/` were generated with Nano Banana and show approximate control locations.
- **Trademarks:** Razer and Naga are trademarks of their respective owners. This project is not affiliated with or endorsed by Razer.
