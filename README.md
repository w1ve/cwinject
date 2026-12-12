# CW Inject by W1VE

[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6?logo=windows&logoColor=white)](#requirements)
[![Tauri](https://img.shields.io/badge/Tauri%202-24C8DB?logo=tauri&logoColor=white)](https://tauri.app)
[![Rust](https://img.shields.io/badge/Rust-stable-000000?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Release](https://img.shields.io/github/v/release/w1ve/cwinject?include_prereleases&label=release)](https://github.com/w1ve/cwinject/releases)
[![Downloads](https://img.shields.io/github/downloads/w1ve/cwinject/total)](https://github.com/w1ve/cwinject/releases)
[![License](https://img.shields.io/github/license/w1ve/cwinject)](https://github.com/w1ve/cwinject/blob/main/LICENSE)

A small Windows tray app that puts CW keying back on the CAT line while a
Win4xxx program owns the radio.

> Radios which support CW Keying over RTS or DTR cannot be directly keyed if a
> Win4xxx application is running. By using VSPE or COM0COM, you create virtual
> serial port pairs, and this will inject the appropriate DTR/RTS keying into
> the CAT connection.

## What it does

- Relays Icom CI-V (CAT) both ways between the real radio port and the CAT app
  port, byte for byte.
- Copies DTR/RTS from a key port (for example N1MM) to the radio port.
- Leaves the CAT app in charge of the radio. The key line is added, not taken
  away.

## Connections

```mermaid
flowchart LR
  R["RADIO<br/>Icom CI-V<br/>COM3 real"] <-->|"bi-directional COM"| A["CW Inject"]
  A <-->|"virtual pair<br/>COM1 / COM5"| W["Win4XXX<br/>3rd-party CAT"]
  N["N1MM"] -->|"virtual pair COM6 / COM2<br/>DTR/RTS only"| A
  N <-->|"virtual pair<br/>COM10 / COM11"| W
```

Port numbers are examples. Use the ports you have.

| Port in the app | What it is | Example |
| --- | --- | --- |
| Radio port | Real port of the radio, CAT in and out, DTR/RTS out | COM3 |
| CAT app port | One side of a virtual pair, the CAT app uses the other side | COM1 / COM5 |
| CW key port | One side of a virtual pair, the logger uses the other side | COM2 / COM6 |

The CW key port carries no data. It carries DTR/RTS only.

## Requirements

- Windows 10 or 11, 64-bit.
- WebView2 (installed on most Windows 10 and 11 systems).
- VSPE or COM0COM to make the virtual port pairs.

## Use

1. Start the app. It shows a blue **CW** icon in the tray.
2. Open the **Configuration/Logging** tab.
3. Pick the radio port, the CAT app port and the CW key port. **Refresh** lists
   the ports again.
4. Press **Start**. The log shows each port as it opens.
5. Close the window to hide it to the tray. Use the tray menu to show it again
   or to **Exit**.

Only one copy runs at a time. If you start the exe again, it shows the window of
that copy and exits, so you cannot start two relays on the same ports.

## File menu

The window has a small **File** menu:

- **About CW Inject** shows the version, the author, the MIT licence, the GitHub
  link and a feedback mail address. The links open in your browser and mail
  program.
- **Exit** closes the ports, stops the worker threads, removes the tray icon and
  ends the program. The **Exit** item in the tray menu does the same.

## The blue CW icon

The program carries a blue square with a white **CW**. Windows shows it on the
file, in the taskbar and in the tray. When your key line goes down, the tray
icon and the **CW** logo in the window turn red. They go blue again when the key
line is released.

The exe and the tray icon use the same drawing, so they always look the same.

The app keeps the settings in `%APPDATA%\cw-inject\settings.txt`.

## Build from source

You need Rust (stable, MSVC toolchain), the MSVC C++ build tools and the
Windows 10/11 SDK. No Node or npm is needed: the window is plain HTML, CSS and
JavaScript, and the Tauri API is used from the page.

```sh
cargo build --release
```

The program is `target\release\cw-inject.exe`. It runs by itself; the `ui`
folder is built into the program.

Layout of the source:

| Path | What is in it |
| --- | --- |
| `src/main.rs` | Tauri shell: window, tray, commands |
| `src/serial.rs` | Win32 serial code, relay threads, settings |
| `ui/` | The two tabs, the diagram, the log |
| `build.rs` | Embeds the Windows manifest (common controls, DPI) and the icon |
| `icons/icon.ico` | The blue CW icon of the exe and the taskbar |
| `backup/` | Earlier Win32 version, kept for reference |

## Status

Beta. The CAT relay, the key copy and the tray work on a test PC. The CW key
path is not yet proven with every logger.

## License

MIT. Copyright (c) 2026 Gerry Hull, W1VE. See [LICENSE](LICENSE).
