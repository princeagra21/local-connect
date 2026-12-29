# Build Local Connect on Windows

The desktop app combines a Tauri window, a React interface, Rust session services and native Windows C++ components. Build on Windows x64 with the MSVC toolchain. The portable and installed variants use separate per-user profiles.

## Prerequisites

- Windows 11 x64 with Microsoft Edge WebView2 Runtime.
- Visual Studio C++ Build Tools with the Desktop development with C++ workload and a Windows SDK.
- Rust with the `x86_64-pc-windows-msvc` target, Cargo, rustfmt and Clippy.
- Git, Node.js, npm and PowerShell. The first build downloads dependencies.

The 0.1.6 development environment used Rust 1.96.0, MSVC 14.51, Windows SDK 10.0.26100.0, Node.js 26.15.0 and npm 11.21.3. These are reference versions. [Cargo.lock](../Cargo.lock) and [package-lock.json](../apps/desktop/package-lock.json) pin the dependency graph.

## Verify a download

Download one package and `SHA256SUMS.txt` from the [same release](https://github.com/princeagra21/local-connect/releases). In PowerShell, run this in your download folder with your package name.

~~~powershell
$file = 'Local-Connect-Portable-0.1.8.zip'
$hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
if ("$hash  $file" -notin (Get-Content -LiteralPath SHA256SUMS.txt)) { throw 'Checksum mismatch' }
"Verified $file"
~~~

This checks that the file matches the release. The preview binaries do not carry an Authenticode signature.

## Build all three Windows packages

~~~powershell
git clone https://github.com/princeagra21/local-connect.git
Set-Location local-connect
.\scripts\Build.ps1 -TestUI
~~~

The script checks the app versions, installs locked dependencies, builds the interface, runs the Playwright layouts and Rust tests, then bundles the two installers before building the separate portable program. It checks installer metadata, reads the MSI file list and verifies every ZIP entry. Find the MSI, setup EXE, portable ZIP and `SHA256SUMS.txt` under `release/<version>/`. Omit `-TestUI` to skip Playwright locally.

Tauri downloads WiX, NSIS and the offline WebView2 installer during packaging. The MSI installs for all users. The EXE installs for the current user. Both include the license and third-party notices. The portable ZIP requires WebView2 on the target PC.

## GitHub Actions and releases

[Windows CI and release](../.github/workflows/windows.yml) tests and packages pull requests to `main`, pushes to `main` and manual runs. The Windows job checks the packages with 7-Zip and SHA-256. Pull requests cannot publish. Pushes and manual runs retain the Windows artifact for three days.

When the tested commit is still the tip of `main`, a separate job can create a GitHub release and its `vX.Y.Z` tag. It verifies the downloaded artifact, uploads exactly the three packages and checksum file, then compares GitHub's four SHA-256 digests with the local files. Versions beginning with `0.` are marked as pre-releases. Published versions are never overwritten.

To ship a new version, update the workspace version and lockfile, the desktop npm version and lockfile, the Tauri version, the portable window title, [quick start](../START-HERE.md) and [notices](../THIRD-PARTY-NOTICES.txt) together. Add optional release notes in `docs/releases/<version>.md` for the top of the GitHub release page. Merge the tested change to `main`. The workflow creates the tag itself. An existing tag without a release stops publication for review.

For a retry, use [Actions → Windows CI and release → Run workflow](https://github.com/princeagra21/local-connect/actions/workflows/windows.yml) on `main`. A manual run on a different branch only builds and verifies the packages. Live remote sessions, clean-machine installs and upgrades remain [separate manual checks](../tests/two-pc/README.md).

## Portable build

Run from the repository root.

~~~powershell
npm.cmd ci --prefix apps/desktop
npm.cmd run portable --prefix apps/desktop
.\scripts\Stage-Portable.ps1
~~~

Tauri builds the web assets and writes `target/release/local-connect.exe`. The staging script checks the product and version, writes `portable/Local-Connect-Portable.exe`, adds the guide, license, dependency notices and checksum, and verifies the ZIP entries against the staged files. Staging replaces the previous local ZIP of the same version. Quit a running copy from the staging folder first.

For side-by-side testing, run `.\scripts\Stage-Portable.ps1 -SideBySide`. This stages the executable and companion files in `Local-Connect-Portable-<version>/` and leaves the `portable` folder unchanged. Both paths use the same portable profile. Open only one at a time.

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

Run the [native window check](../tests/viewer/ViewerCheck.cpp) and [file copy check](../tests/clipboard/ClipboardCheck.cpp) in a Visual Studio x64 Developer PowerShell at the repository root. The window test checks badge movement, Stop, Cancel and viewer controls without sending input to other apps. The copy test uses in-memory clipboard storage with real Windows Shell objects and copies generated files into a temporary folder. It leaves the user's clipboard alone.

~~~powershell
New-Item -ItemType Directory -Force -Path .work
cl.exe /nologo /std:c++17 /EHsc /utf-8 /DUNICODE /D_UNICODE /DNOMINMAX /Fo.work/ViewerCheck.obj /Fe.work/ViewerCheck.exe tests/viewer/ViewerCheck.cpp /link d2d1.lib dwrite.lib user32.lib gdi32.lib wtsapi32.lib
.\.work\ViewerCheck.exe
cl.exe /nologo /std:c++17 /EHsc /utf-8 /DUNICODE /D_UNICODE /DNOMINMAX /DWIN32_LEAN_AND_MEAN /D_WIN32_WINNT=0x0A00 /Fo.work/ClipboardCheck.obj /Fe.work/ClipboardCheck.exe tests/clipboard/ClipboardCheck.cpp /link user32.lib gdi32.lib wtsapi32.lib shell32.lib ole32.lib oleaut32.lib uuid.lib advapi32.lib crypt32.lib iphlpapi.lib ws2_32.lib
.\.work\ClipboardCheck.exe
cargo test --release --locked -p lc-core moving_desktop -- --ignored --nocapture
~~~

The motion test encodes a generated scene and decodes it over loopback QUIC. Set `LC_MOTION_SOFTWARE=1` to test the software encoder or `LC_MOTION_COPY=1` for concurrent test file transfers. The FPS figure counts decoded pictures and excludes physical display and LAN latency.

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
