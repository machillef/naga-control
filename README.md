# Naga Control

Naga Control 0.2.0 is a native [Blood](https://github.com/anomalyco/blood) desktop
app for one Razer Naga V3 Pro on Windows or Linux. It runs without Synapse.
On refresh the app tries the 2.4 GHz receiver (1532:00E8, HID interface 3), then paired Bluetooth
LE (068E:00E9). Edits stay on the connection that loaded the settings.
Wake the mouse and refresh after switching modes.

The receiver supports battery, DPI stages, buttons, lighting and the sleep
timer on both platforms. Bluetooth on Linux uses BlueZ and supports battery,
DPI and the sleep timer only. The receiver and Bluetooth have separate local
lighting presets. The Blood build has been tested with a physical receiver
on Linux. Windows receiver I/O, both Bluetooth transports and all writes
still need hardware verification on this build. The existing v0.1.0 download
is Bluetooth-only and predates this migration.

## Download

For the Blood version, build from source or use a verified Windows x64
[main branch build](https://github.com/machillef/naga-control/actions/workflows/ci.yml?query=branch%3Amain).
For tagged versions, get the Windows x64 ZIP and its matching SHA-256 file from
[GitHub Releases](https://github.com/machillef/naga-control/releases/latest).
Compare the output of `Get-FileHash .\<filename>.zip -Algorithm SHA256` with
the checksum before extracting the ZIP. Run `naga-control.exe` from the
extracted folder. The executable is unsigned.

## Build and run

Use Blood **0.0.28** on x86-64. Keep its toolchain outside the source
directory. All application code, including the UI and device protocols, is
in `src/*.blood`. The native host and OS libraries provide graphics,
Bluetooth and HID access. Run from the repository root or copy `assets/`
next to the executable. `--demo` uses an in-memory mouse and skips preset
files. Omit it to read the real device.

### Windows

Use an x64 Visual Studio developer PowerShell with the Windows SDK and LLVM.
Download [HIDAPI 0.16.0](https://github.com/libusb/hidapi/releases/tag/hidapi-0.16.0)
and extract `hidapi-win.zip` outside this directory. Set `HIDAPI_ROOT` to
the folder containing `x64`. For the exact archive checksums and SDK paths
see [CI](.github/workflows/ci.yml).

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

Install Clang 19+, LLD, HIDAPI (hidraw), libsystemd, Vulkan and the
[Blood UI Linux dependencies](https://github.com/anomalyco/blood/tree/v0.0.28/pkg/ui)
including wgpu-native v29, FreeType, Fontconfig, HarfBuzz, XCB, xkbcommon
and Wayland headers. For Bluetooth, pair and connect with BlueZ first.
Discovery uses `busctl`. The UI uses Inter if available.

```sh
blood pkg fetch
blood build --frozen -o naga-control
./naga-control --demo
```

The Linux UI follows Omarchy theme changes. Use `--light` or
`--no-omarchy-theme` to select a built-in palette. A local
`~/.config/naga-control/theme.toml` can override colors using hex values.
Set `follow_omarchy = true` to layer these on top of the desktop palette.
`--omarchy-theme` also enables sync in demo mode. `--reduced-motion`
disables gauge transitions.

If access to the receiver is denied, put these two lines in
`/etc/udev/rules.d/70-naga-control.rules` on a systemd desktop.

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1532", ATTRS{idProduct}=="00e8", ENV{.NAGA_RECEIVER}="1"
SUBSYSTEM=="hidraw", ENV{.NAGA_RECEIVER}=="1", ATTRS{bInterfaceNumber}=="03", TAG+="uaccess"
```

Run `sudo udevadm control --reload-rules`, then reconnect the receiver.
Run the app as your desktop user. Presets use `$XDG_DATA_HOME/NagaControl`
or `~/.local/share/NagaControl`. On Omarchy, try
`env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET ./naga-control`
if the native Wayland window freezes.

### Connecting

Run one instance at a time. Close other mouse configuration tools before
connecting. If the mouse is asleep, wake it and select **Refresh**.
**Refresh and close ask before discarding unsaved edits.** The app refreshes automatically once a
minute when there are no pending edits. After a connection failure, **Try again**
and automatic retries keep drafts if the same mouse and edited settings still
match. A conflict pauses automatic retries. Reconnect the original mouse and
select **Try again**, or use **Refresh** to
discard the edits.

## Change settings

- **Sensitivity** displays up to five stages. Drag a slider or enter 100 to
  50,000 DPI. **Active** marks the current stage. **Next** marks the stage
  that will become active when you select **Apply DPI**. Mint numbers show
  edits. For independent X and Y values, open **X / Y axes** and click **Linked**.
  Applying saves all edited stages together.
- **Power** shows the current sleep timer. Select 1 to 15 minutes of inactivity
  and choose **Apply timer**. The app checks the current value before writing
  and reads it back to verify the change. This affects the mouse alone.
- **Lighting** lets you select the wheel, logo or side panel in the top view.
  The preview stays local until you select **Apply lighting**. A dot marks
  each edited zone. Apply saves the selected zone. Some effects affect all
  zones. The mouse stores brightness, but effects can reset after sleep or
  power loss. After a verified change, the app saves a versioned preset per
  mouse and zone under `%LOCALAPPDATA%\NagaControl`. Select **Load saved**
  to preview it, then **Apply lighting** to restore it. Connecting never
  replays presets. Wave presets retain direction and speed. Older five-byte
  files load with the original defaults. Use **Retry local saves** on any tab
  to retry all pending files, even while disconnected. This saves the last
  verified effects to disk without sending device commands. Effects such as Pulse
  cannot be saved locally. Older development builds cannot read new presets.
  A verified preset belongs to the zone you applied it to. Changes to other
  zones do not replace their pending saves. If reading another zone fails
  after verification, the app still saves your selected preset or offers a
  local retry. Reconnect to check the remaining zones.
  **Load saved** can still preview an older file while a replacement is pending.
  Closing during a lighting change waits for verification and local saving.
  If a save fails, keep the app open to retry or discard the pending saves.
- **Buttons** maps the top buttons, middle click and side plates. The quick
  preset immediately assigns Forward and Back to the two DPI buttons.
  **Restore DPI Up / Down** immediately restores their factory actions.
  Individual changes require **Apply mapping**. The app checks both stored
  and live mappings before and after writing. Both values are displayed
  below the slot selector. Choose **Use live action for both** and then
  **Apply mapping** to replace a different stored mapping. **Undo last change** restores both previous
  values for the last individual remap in this session.
- **Performance** shows device configuration times. These timings do not
  measure pointer latency or polling rate. **Copy trace** copies the last
  operation to the clipboard.

If a write fails, refresh and check the mouse before retrying. A disconnect
can leave a preset partially applied. There is no automatic retry or rollback.

The layout follows Windows display scaling. Use Ctrl with plus or minus to
zoom and Ctrl+0 to reset.

## Verification

The following checks require no mouse. On Windows set `BLOOD_TEST_COHORT=0`
as above so native test processes can find `hidapi.dll`. Use `.\naga-control.exe`
instead of `./naga-control`.

```sh
blood lint --frozen
blood test --frozen
./naga-control --demo --inspect
./naga-control --demo --headless-render screenshots/dark
./naga-control --demo --light --width 620 --height 650 --headless-render screenshots/light
./naga-control --demo --motion-trace
```

Tests cover simulated BLE exchanges, stale settings, write verification,
connection failures and headless UI interactions. Third-party reviews are
optional and manual. `--motion-trace` samples encoded geometry at 8,333,333 ns
intervals. A visible `--demo --live-check` checks worker startup, reports
host frame intervals and waits for five quiet seconds. Presentation is
limited by the display and compositor.

CI also builds and checks the Windows x64 ZIP on pull requests. Only pushes
to the public upstream `main` upload a package. Open the successful CI run
and download the artifact named for its commit. It contains the ZIP and its
SHA-256 file and expires after seven days. These builds may share a version
number. Only GitHub Releases are official releases.

To package a fresh Windows build, point `BLOOD_ROOT` at the extracted
toolchain directory containing `LICENSE`. Put the matching HIDAPI
`LICENSE-bsd.txt` at the root of `HIDAPI_ROOT` as in CI. Run with Python 3.11+:

```powershell
blood build --frozen -o naga-control.exe
python -I .github/package.py
```

The script checks both binaries for architecture and local build paths,
bundles the DLL, images and notices, then verifies the archive under `dist/`.

For a read-only hardware check, close the app and wait for the Windows
executable to finish in PowerShell. Run from the repository root.

```powershell
$trace = Start-Process -FilePath .\naga-control.exe -ArgumentList '--trace' -Wait -PassThru
if ($trace.ExitCode -notin 0, 1) { throw "No fresh trace. Exit code $($trace.ExitCode)" }
Get-Content -LiteralPath .\naga-trace.txt
```

Exit code 0 means the reads succeeded. Code 1 means a read failed and the
log contains diagnostics. Code 2 means writing the log failed and an older
file may still exist. Linux: `./naga-control --trace`. Bluetooth exchanges
check a 15-second job deadline. A blocking native call on Windows can
outlast that deadline. After a
write timeout the outcome is unknown. Cancellation cannot guarantee a pending
write stopped. Let the mouse reconnect and verify the values again before
making another change.

Review traces and screenshots for personal data
before sharing.

Earlier Windows hardware checks confirmed DPI, lighting and button reads. One
physical power cycle preserved the selected stage and its DPI values.
Stored button writes and failure handling have only been tested in simulation
in this project. A successful readback alone cannot prove persistence.

## Credits and licensing

Copyright (c) 2026 machillef. The original project code is available under
the [MIT License](LICENSE). This license does not grant rights to third-party
trademarks or replace third-party licenses.

The Bluetooth implementation uses [OpenSnek's protocol documentation](https://github.com/gh123man/OpenSnek/blob/main/docs/protocol/BLE_PROTOCOL.md)
and [Naga V3 Pro hardware captures](https://github.com/gh123man/OpenSnek/tree/main/captures/ble/2026-10-18-naga-v3-pro/follow-up)
as references. [OpenSnek](https://github.com/gh123man/OpenSnek/blob/main/LICENSE)
is licensed under Apache-2.0.

The bundled [Inter](assets/Inter-OFL.txt) and [JetBrains Mono](assets/JetBrainsMono-OFL.txt)
fonts retain their respective copyrights and SIL Open Font License 1.1 terms.
Include both font notices when distributing builds. Blood and HIDAPI retain
their own licenses. The Windows archive includes their notices in `notices/`.

The mouse illustrations were generated with Nano Banana and show approximate
control locations. Razer and Naga are trademarks of their respective owners.
This project is neither affiliated with nor endorsed by Razer.
