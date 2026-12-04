# ScanBridge

Scanner redirection for Remote Desktop. Users scan on a Windows Remote Desktop (RDS) server, or in
RemoteApps such as a Microsoft Access database, with the scanner plugged into their own computer.

ScanBridge is a single desktop app written in Rust with [egui](https://github.com/emilk/egui). It
runs as the **server** on the Remote Desktop session host and as the **client** on each user's
computer.

## How it works

```
 User's PC                                   RDS server
 ┌────────────────────────┐                  ┌───────────────────────────────┐
 │ Scanner (TWAIN / WIA)  │                  │ Access / any TWAIN program    │
 │        │               │                  │        │                      │
 │ ScanBridge client      │  RDP virtual     │ "ScanBridge" TWAIN driver     │
 │ (tray icon)            │◄────channel─────►│        │                      │
 │        │               │   (SCANBRDG)     │ ScanBridge server (scan UI)   │
 │ scanbridge_rdp.dll     │                  │                               │
 │ (RDP client plugin)    │                  │                               │
 └────────────────────────┘                  └───────────────────────────────┘
```

- **Scanner driver** (`twain-ds/`): a TWAIN data source installed on the server (32- and 64-bit).
  Programs that scan through TWAIN see a scanner called "ScanBridge". When they ask for pages, the
  driver writes their settings to `param.ini`, starts `ScanBridge.exe /datasource` in the user's
  session, waits, and reads the pages back from a multi-page TIFF.
- **Remote Desktop channel** (`src/rdpchan.rs`, `rdp-plugin/`): the server opens the dynamic
  virtual channel `SCANBRDG`. On the user's computer a plugin loaded by Windows App / Remote
  Desktop Connection passes it to the ScanBridge client. Scans travel inside the RDP connection,
  so it works through gateways, Azure Virtual Desktop and the internet without opening ports.
- **Network fallback** (`src/link.rs`, `src/hub.rs`): the server can also reach a client directly
  over TCP (port 47501), or clients can connect to a hub on the server (port 47800).
- **Page transfer**: raw pixels, JPEG at a set quality (default 70) when lossy compression is
  allowed, or lossless PNG.

## Features

- Scan window with profiles: scanner, source (flatbed / feeder / duplex), resolution (1–1200 dpi),
  colour mode, brightness, contrast, threshold, invert, skip blank pages, page size.
- Save to PDF, TIFF (multi-page), JPEG, PNG or BMP, or hand the pages straight to the calling
  program.
- Server settings, connected users and a small rotating log.
- One-click install as server or client (`Tools > Install on this computer`, or
  `ScanBridge.exe --install server|client`).
- Interface in English, German, Spanish and French.
- Free to use: no licence keys, trials or registration.

## Project layout

| Path | What |
|---|---|
| `src/` | The app (server and client UI, scanning, export, install, link) |
| `twain-ds/` | The TWAIN data source (scanner driver) for the server |
| `rdp-plugin/` | The Remote Desktop client plugin (`scanbridge_rdp.dll`) |
| `build-windows.sh` | Cross-builds the Windows release from a Mac |

## Building

Run it locally (macOS / Linux / Windows) for development:

```bash
cargo run
```

Save a screenshot of the main window without opening it:

```bash
cargo run -- --screenshot shot.png
```

Build the Windows release from a Mac (needs the `x86_64-pc-windows-gnu` and `i686-pc-windows-gnu`
rustup targets and `mingw-w64`, e.g. `brew install mingw-w64`):

```bash
./build-windows.sh
```

The output is `dist/windows/ScanBridge.exe` (the driver is embedded in it) and
`dist/windows/scanbridge_rdp.dll`.

## Installing

1. **On the RDS server** (every session host): run `ScanBridge.exe`, open
   *Tools > Install on this computer* and click *Install as server*. This also installs the
   "ScanBridge" TWAIN driver.
2. **On each user's computer**: run `ScanBridge.exe` and click *Install as client*. The client
   starts with Windows and lives in the tray. Reopen any open RemoteApps once.
3. **Scan**: in the program on the server, pick the scanner "ScanBridge" and scan as usual.

If no scanner shows up, ScanBridge explains why in red under the scanner list. The driver writes a
log to `%APPDATA%\ScanBridge\twain.log` in the user's server session.

## License

MIT, see [LICENSE](LICENSE).
