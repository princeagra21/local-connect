<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128.png" width="80" height="80" alt="">
</p>

<h1 align="center">Local Connect</h1>

<p align="center"><strong>Remote desktop for Windows, right on your LAN.</strong></p>

<p align="center">
  Use your Wi-Fi laptop to control a wired desktop or work in a Hyper-V guest.<br>
  Pair once, then reconnect from your saved computers. No account, cloud relay or router login.
</p>

<p align="center">
  <a href="https://github.com/princeagra21/local-connect/releases"><strong>Download for Windows</strong></a> &nbsp;·&nbsp;
  <a href="docs/BUILDING.md">Build from source</a> &nbsp;·&nbsp;
  <a href="docs/USAGE.md">Pair two PCs</a> &nbsp;·&nbsp;
  <a href="START-HERE.md">Hinglish guide</a> &nbsp;·&nbsp;
  <a href="LICENSE">MIT license</a>
</p>

<table>
  <tr>
    <th width="33%">1 &nbsp; Find a PC</th>
    <th width="34%">2 &nbsp; Compare codes</th>
    <th width="33%">3 &nbsp; Connect</th>
  </tr>
  <tr>
    <td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/discover-dark.png"><img src="docs/images/discover-light.png" width="100%" alt="Devices lists Studio PC with a Pair button, two Wi-Fi devices and a Hyper-V guest."></picture></td>
    <td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/verify-dark.png"><img src="docs/images/verify-light.png" width="100%" alt="Verify computer asks you to compare the eight-digit code on both screens."></picture></td>
    <td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/connected-dark.png"><img src="docs/images/connected-light.png" width="100%" alt="Studio PC is connected. The saved computers show their current availability."></picture></td>
  </tr>
</table>

<p align="center"><sub>Captured from the 0.1.6 interface with sample devices and a demonstration code. <a href="docs/BUILDING.md#reproduce-the-screenshots">Reproduce the screenshots</a></sub></p>

**Windows x64 · Preview** &nbsp; [![Windows CI and release](https://github.com/princeagra21/local-connect/actions/workflows/windows.yml/badge.svg)](https://github.com/princeagra21/local-connect/actions/workflows/windows.yml)

Choose one package per PC from [GitHub Releases](https://github.com/princeagra21/local-connect/releases). See [what changed in 0.1.8](docs/releases/0.1.8.md). Local pairing and reconnect tests have passed. A full session between separate physical PCs over mixed Ethernet and Wi-Fi still needs verification.

| Package | Best for | WebView2 |
| --- | --- | --- |
| **Setup EXE** | Installing for your Windows account | Offline installer included |
| **MSI** | All users on a PC or an IT-managed deployment | Offline installer included |
| **Portable ZIP** | Running from an extracted folder | Required on the PC |

These preview builds are unsigned. [Check the SHA-256 hash](docs/BUILDING.md#verify-a-download) against the release before opening a download. Portable and installed copies keep separate device IDs and pairings.

## What you can do

- **Find a machine without typing its IP.** See PCs that respond to Local Connect in **Nearby**. Check other devices Windows has seen on Ethernet, Wi-Fi or a Hyper-V switch.
- **Work on the existing desktop.** Use your mouse and keyboard in a window or full screen. Video uses Windows Media Foundation for H.264 with a JPEG fallback.
- **Copy across PCs.** Copy text or regular files on either side and paste on the other. One transfer can contain up to 100 files totaling 2 GiB.
- **Choose who can return.** Compare an eight-digit code on both screens. The host approves future access and can pause connections or revoke an individual computer.

## Get started

Use two awake, unlocked Windows PCs on the same trusted IPv4 subnet. To compile your own copy, follow the [Windows build guide](docs/BUILDING.md).

1. Open **Local Connect** on both PCs. For the portable version, extract the full ZIP first and open **Local-Connect-Portable.exe**.
2. On the PC you want to control, open **My ID** and check that the intended adapter says **Listening**. If Windows marks your trusted office LAN as Public, review **Trust & remember** on that PC.
3. On the other PC, choose **Pair** beside the correct computer in **Nearby**. Match the device ID and compare all eight digits. Choose **Codes match** on the controller and **Allow future access** on the host only when they agree.
4. Double-click the saved computer when it shows **Online**. Hover over or click the arrow on the left edge for **Minimize**, **Window mode** or **Disconnect**. Use **Show** in Devices to return to your session.
5. Drag the **Sharing** badge by its dots or label to move it out of the way. To transfer a file, copy it in Explorer after connecting. Wait for **Files ready**, then paste into an Explorer folder on the other PC.

If a saved PC shows **Locked**, double-click it for [Windows sign-in options](docs/USAGE.md#locked-computers). Windows Remote Desktop requires separate permissions.

> [!IMPORTANT]
> The controller can act as the signed-in Windows user. Both clipboards share eligible new content during a session, including files. Avoid copying secrets while connected. **Stop** ends the session. To remove future access, use **My ID → Who can access this computer → Revoke**.

## A computer appears without a Pair button

**On your network** means Windows has seen an address. It may be a sleeping PC, a virtual adapter or another device. **Pair** appears when Local Connect receives a matching app response. Open Local Connect on the other computer, check **Listening**, then choose **Check** beside its address.

Wired and wireless devices can share a LAN. Guest Wi-Fi, client isolation, separate subnets and firewall rules can prevent direct connections even when both PCs have internet access. [Troubleshoot discovery and connections](docs/USAGE.md#troubleshooting).

## Explore the project

| Goal | Start here |
| --- | --- |
| Build, test or run from source | [Windows build guide](docs/BUILDING.md) |
| Use clipboard, files and saved devices | [User guide](docs/USAGE.md) · [Hinglish guide](START-HERE.md) |
| Understand discovery, pairing and video | [Architecture and protocol](DESIGN.md) |
| Review access and privacy | [Security notes](SECURITY.md) |
| Test on two machines or propose a change | [Test plan](tests/two-pc/README.md) · [Contributing](CONTRIBUTING.md) |

Local Connect is maintained by [@princeagra21](https://github.com/princeagra21) and released under the [MIT License](LICENSE). Dependencies retain their own [licenses and notices](THIRD-PARTY-NOTICES.txt).
