# Naga Control

Configure one Razer Naga V3 Pro on Windows or Linux. On refresh the app
tries the 2.4 GHz receiver (1532:00E8, HID interface 3), then paired Bluetooth
LE (068E:00E9). Edits stay on the connection that loaded the settings.
Wake the mouse and refresh after switching modes.

The receiver supports battery, DPI stages, buttons, lighting and the sleep
timer on both platforms. Bluetooth on Linux uses BlueZ and supports battery,
DPI and the sleep timer only. The receiver and Bluetooth have separate local
lighting presets. Receiver reads were checked on Windows and Linux. Sleep
timer writes were checked on Linux; other receiver writes still need physical
verification. The existing v0.1.0 download is Bluetooth-only.

## Download

Get the Windows x64 ZIP and its matching SHA-256 file from
[GitHub Releases](https://github.com/machillef/naga-control/releases/latest).
Compare the output of `Get-FileHash .\<filename>.zip -Algorithm SHA256` with
the checksum before extracting the ZIP. Run `naga-control.exe` from the
extracted folder. The executable is unsigned.

## Build and run

Install stable [Rust for Windows](https://rustup.rs/) (1.88 or later) with the MSVC toolchain,
Visual Studio C++ Build Tools and a Windows SDK. Plug in the receiver or pair the mouse over Bluetooth. From the repository root, run in PowerShell

```powershell
cargo build --locked --release
.\target\release\naga-control.exe
```

### Linux and Omarchy

Install Rust 1.88 or later, a C/C++ toolchain, pkg-config and the desktop
OpenGL and X11 or Wayland libraries. For Bluetooth, connect with BlueZ first.
Build with `cargo build --locked --release` and run `target/release/naga-control`.
For a read-only check, add `--trace` and inspect `naga-trace.txt`.

If access to the receiver is denied, put these two lines in
`/etc/udev/rules.d/70-naga-control.rules` on a systemd desktop.

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1532", ATTRS{idProduct}=="00e8", ENV{.NAGA_RECEIVER}="1"
SUBSYSTEM=="hidraw", ENV{.NAGA_RECEIVER}=="1", ATTRS{bInterfaceNumber}=="03", TAG+="uaccess"
```

Run `sudo udevadm control --reload-rules`, then reconnect the receiver.
Run the app as your desktop user. Presets use `$XDG_DATA_HOME/NagaControl`
or `~/.local/share/NagaControl`. On Omarchy, try
`env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET target/release/naga-control`
if the native Wayland window freezes.

### Connecting

Run one instance at a time. Close other mouse configuration tools before
connecting. If the mouse is asleep, wake it and select **Refresh**.
**Refresh discards unsaved edits.** The app refreshes automatically once a
minute when there are no pending edits. After a connection failure, **Try again**
and automatic retries keep drafts if the same mouse and edited settings still
match. A conflict pauses automatic retries. Reconnect the original mouse and
select **Try again**, or use **Refresh** to
discard the edits.

## Change settings

- **Sensitivity** displays up to five stages. Drag a slider or enter 100 to
  50,000 DPI. **Active** marks the current stage. **Next** marks the stage
  that will become active when you select **Apply DPI**. Mint numbers show
  edits. For independent X and Y values, open **Advanced** and clear **Link**.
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
  files load with the original defaults. If local saving fails, use **Retry save**
  in that zone before closing the app. It saves the last verified effect to
  disk without sending another device command. Use **Retry local saves** on any tab
  to retry all pending files, even while disconnected. Effects such as Pulse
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
  and live mappings before and after writing. Hover over **Live only** to
  see a different stored action. **Undo last change** restores both previous
  values for the last individual remap in this session.
- **Performance** shows device configuration times. These timings do not
  measure pointer latency or polling rate. **Copy trace** copies the last
  operation to the clipboard.

If a write fails, refresh and check the mouse before retrying. A disconnect
can leave a preset partially applied. There is no automatic retry or rollback.

The layout follows Windows display scaling. Use Ctrl with plus or minus to
zoom and Ctrl+0 to reset.

## Verification

GitHub Actions runs **Windows Rust checks** and **Linux Rust checks** without
a mouse. Run the Rust checks locally with

```powershell
cargo +stable fmt --check
cargo +stable clippy --locked --release --all-targets -- -D warnings
cargo +stable test --locked --release
cargo +stable build --locked --release
```

Tests cover simulated BLE exchanges, stale settings, write verification,
connection failures and headless UI interactions. Third-party reviews are
optional and manual.

CI also builds and checks the Windows x64 ZIP on pull requests. Only pushes
to the public upstream `main` upload a package. Open the successful CI run
and download the artifact named for its commit. It contains the ZIP and its
SHA-256 file and expires after seven days. These builds may share a version
number. Only GitHub Releases are official releases.

To package locally, set these variables in PowerShell before the release
build to omit local paths, then run the packaging script with Python 3.11+
from the repository root.

```powershell
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$HOME=/build/home" + [char]31 + "--remap-path-prefix=$PWD=/build/naga-control"
$env:CARGO_PROFILE_RELEASE_STRIP = "symbols"
cargo +stable build --locked --release
python -I .github/package.py
```

The script checks the executable architecture and build paths, collects
licenses from the locked dependencies, and verifies the archive under
`target/release/dist`.

For a read-only hardware check, close the app and wait for the Windows
executable to finish in PowerShell. Run from the repository root.

```powershell
$trace = Start-Process -FilePath .\target\release\naga-control.exe -ArgumentList '--trace' -Wait -PassThru
if ($trace.ExitCode -notin 0, 1) { throw "No fresh trace. Exit code $($trace.ExitCode)" }
Get-Content -LiteralPath .\naga-trace.txt
```

Exit code 0 means the reads succeeded. Code 1 means a read failed and the
log contains diagnostics. Code 2 means writing the log failed and an older
file may still exist. Each Bluetooth job has a 15-second deadline. After a
write timeout the outcome is unknown. Cancellation cannot guarantee a pending
write stopped. Let the mouse reconnect and verify the values again before
making another change.

Review traces and screenshots for personal data
before sharing.

Windows hardware checks confirmed DPI, lighting and button reads. One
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
Include both font notices when distributing builds. Rust dependencies retain
their own licenses.

The mouse illustrations were generated with Nano Banana and show approximate
control locations. Razer and Naga are trademarks of their respective owners.
This project is neither affiliated with nor endorsed by Razer.
