# Build Local Connect on Windows

The desktop app combines a Tauri window, a React interface, Rust session services and native Windows C++ components. Build on Windows x64 with the MSVC toolchain. The portable and installed variants use separate per-user profiles.

## Prerequisites

- Windows 11 x64 with Microsoft Edge WebView2 Runtime.
- Visual Studio C++ Build Tools with the Desktop development with C++ workload and a Windows SDK.
- Rust with the `x86_64-pc-windows-msvc` target, Cargo, rustfmt and Clippy.
- Git, Node.js, npm and PowerShell. The first build downloads dependencies.

The 0.1.6 development environment used Rust 1.96.0, MSVC 14.51, Windows SDK 10.0.26100.0, Node.js 26.15.0 and npm 11.21.3. These are reference versions. [Cargo.lock](../Cargo.lock) and [package-lock.json](../apps/desktop/package-lock.json) pin the dependency graph.

## Portable build

Run from the repository root.

~~~powershell
npm.cmd ci --prefix apps/desktop
npm.cmd run portable --prefix apps/desktop
.\scripts\Stage-Portable.ps1
~~~

Tauri builds the web assets and writes `target/release/local-connect.exe`. The staging script checks the product and version, writes `portable/Local-Connect-Portable.exe`, adds the guide, license, dependency notices and checksum, and verifies the ZIP entries against the staged files. Staging replaces the previous local ZIP of the same version. Quit a running copy from the staging folder first.

Use the entire portable folder on each PC. If you update it later, use the same directory so Windows can recognize existing rules for that path. Local development builds are unsigned. Run only builds from a source you trust.

## Development

~~~powershell
npm.cmd run desktop --prefix apps/desktop
~~~

This starts the desktop shell and the local development server. A browser running Vite alone cannot access the native session services.

## Tests

~~~powershell
cargo fmt --all -- --check
cargo clippy --release --locked --workspace --all-targets -- -D warnings
cargo test --release --locked --workspace
npm.cmd run build --prefix apps/desktop
Push-Location apps/desktop
try {
    npx.cmd playwright install chromium
    npm.cmd test
} finally {
    Pop-Location
}
~~~

The UI suite also accepts `CHROME_EXE` set to a compatible local browser executable. It exercises the compiled UI with a test-only IPC adapter in light, dark and high-contrast layouts.

For the optional two-profile pairing, restart and stream test, use an unlocked Windows test console.

~~~powershell
cargo test --release --locked -p lc-core two_profiles_pair_restart_and_stream -- --ignored --nocapture
~~~

To test discovery on a LAN you administer, set `LC_CHECK_NETWORK=1` for this test process. It sends local discovery requests and reports counts. It uses an isolated temporary profile.

~~~powershell
$env:LC_CHECK_NETWORK = '1'
try {
    cargo test --release --locked -p lc-core current_lan_presence -- --ignored --nocapture
} finally {
    Remove-Item Env:LC_CHECK_NETWORK -ErrorAction SilentlyContinue
}
~~~

The other ignored tests include hardware video checks and a one-frame local screen capture. Use a disposable test desktop before opting into those. See the [two-PC test plan](../tests/two-pc/README.md) for a real session.

## Reproduce the screenshots

After installing Chromium as above, run these commands from the repository root.

~~~powershell
npm.cmd run build --prefix apps/desktop
npm.cmd run screenshots --prefix apps/desktop
~~~

Playwright captures the compiled interface in both color schemes at double pixel density. The [fixture](../apps/desktop/tests/screenshots.mjs) supplies the example names, addresses and session states through the UI test adapter. The screenshots are saved under [docs/images](images/). This process never opens a real remote session or reads the user's saved devices.

## Project layout

| Directory | Purpose |
| --- | --- |
| [apps/desktop](../apps/desktop) | React, TypeScript, Tauri shell and UI tests |
| [crates/core](../crates/core) | Discovery, pairing, sessions and clipboard |
| [crates/lan](../crates/lan) | Local lookup, DNS-SD, QUIC and TLS |
| [crates/platform-windows](../crates/platform-windows) | Native capture, input, rendering and Windows networking |
| [crates/protocol](../crates/protocol) | Message definitions, quotas and validation |
| [crates/media](../crates/media) | Media encoding helpers |
| [crates/storage](../crates/storage) | Local database and saved permissions |
