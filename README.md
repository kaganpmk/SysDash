# System Dashboard

Turn an old phone or tablet into a live system dashboard for your PC.

[Download](https://github.com/kaganpmk/sysdash/releases/latest) · [How it works](#how-it-works)

## What it does

- CPU load + temperature, GPU load/temp/VRAM (NVIDIA, AMD, Intel), RAM, network up/down + ping,
  disks, uptime — updated once per second.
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

| | |
|---|---|
| Memory | ~26 MB |
| CPU | ~0.3% of one core |
| Executable | 0.8 MB |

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
