# System Dashboard

Turn an old phone or tablet into a live system dashboard for your PC.

[Download](https://github.com/kaganpmk/sysdash/releases/latest) · [How it works](#how-it-works) · [Watch the demo](docs/media/dashboard-demo.mp4)

<img src="docs/media/dashboard-mobile.png" width="260" alt="System Dashboard on a phone"> <img src="docs/media/dashboard-desktop.png" width="520" alt="System Dashboard in a browser">

<img src="docs/media/app-window.png" width="380" alt="The PC app window">

## What it does

- CPU load + temperature, GPU load/temp/VRAM (NVIDIA, AMD, Intel), RAM, network up/down + ping,
  disks, uptime — a new frame every 3 seconds, animated smoothly in between.
- The PC app is a single 0.8 MB executable. The UI runs in any browser on your network or anywhere.
- Closing the window while connected keeps the app running in the **system tray** (left-click the
  tray icon to reopen it, right-click for **Open / Disconnect / Quit**).

## Install

1. Download **SystemDashboard.exe** from the latest release.
2. Run it. It installs itself to `%LOCALAPPDATA%\Programs\SystemDashboard` and starts with Windows.
3. The window shows a **connection code**. Set a **password** and press **Save**.
4. Press **Connect**.

## Use it from your phone or tablet

1. Open **https://sysdash.alperpamuk.me** on the device.
2. Enter the connection code and the password.
3. Add it to your home screen for a full-screen dashboard.

## How it works

```
PC app --wss--> Cloudflare Worker relay --wss--> browser
```

- The relay never sees your password: the browser proves knowledge of it with a challenge-response
  (PBKDF2 + HMAC), and the PC verifies.
- The connection code is derived from your hardware, so it is stable per machine.
- No database, no account, no telemetry.

## Performance

Measured on a 16-core laptop, 60-second windows:

| State | Memory (private) | CPU (one core) |
|---|---|---|
| Idle (not connected) | 9.9 MB | 0.00% |
| Connected, no viewer | 10.8 MB | 0.27% |
| Streaming to a viewer | 31.4 MB | 0.42% |

- Executable: **0.9 MB**, single file, no runtime to install.
- Network: **364 bytes per frame**, one frame every 3 s → **~315 MB/month** if left streaming 24/7.
- The 31 MB while streaming is mostly the NVIDIA driver DLL, loaded only when a viewer is
  connected (it is what provides the GPU temperature).

## Uninstall

Run `uninstall.exe` in the install folder, or Settings → Apps.

## Development

- `agent/` — Rust app (Windows)
- `relay/` — Cloudflare Worker + Durable Object + web viewer
- `relay/PROTOCOL.md` — wire protocol

```bash
cd agent && cargo build --release   # agent/target/release/SystemDashboard.exe
```

## License

MIT — see [LICENSE](LICENSE).
