# Repeating the portable 0.1.2 checks

Use the same portable executable and an interactive session on each computer. Use test accounts, a trusted subnet, and only synthetic clipboard samples. Complete the ordinary approval flow on both machines. A previous directional grant is sufficient in its original direction. Do not allow remote input into a nested console that displays its own desktop.

## Local tests

Run these commands from the repository root on a Windows x64 development machine with Media Foundation. The motion test uses two disposable identities, a generated scene with a machine-readable frame number, production QUIC streams, the native encoder and decoder, and an in-memory receiver. It does not inject input or publish to the desktop clipboard. Avoid clipboard changes during the file test because a new copy cancels the previous operation.

~~~powershell
$env:LC_MOTION_COPY = '1'
$env:LC_MOTION_SECONDS = '6'
cargo test --release --offline --locked --workspace -- --include-ignored --nocapture --test-threads=1
cargo clippy --release --offline --locked --workspace --all-targets -- -D warnings
npm.cmd run portable --prefix apps/desktop
npm.cmd test --prefix apps/desktop
~~~

The motion duration supports 2 to 300 seconds. The separate test for an idle desktop checks the final picture after movement stops. The network test uses multicast on the Windows loopback interface. Use two trusted adapters for a real broadcast and Wi-Fi test.

## Local fixtures

From an x64 Visual Studio developer shell, build the standalone C++ checks. Keep these separate from the distributable. KeyboardCheck uses an in-memory destination and expects a Latin layout with unshifted digits. It verifies the native event conversion and flags without sending a keystroke to the desktop.

~~~powershell
cl.exe /nologo /utf-8 /O2 /MT /EHsc /std:c++17 tests\two-pc\ColourCheck.cpp /FeColourCheck.exe
.\ColourCheck.exe
cl.exe /nologo /utf-8 /O2 /MT /EHsc /std:c++17 tests\two-pc\KeyboardCheck.cpp /FeKeyboardCheck.exe /link User32.lib Gdi32.lib Wtsapi32.lib D2d1.lib
.\KeyboardCheck.exe
cl.exe /nologo /utf-8 /O2 /MT /EHsc /std:c++17 tests\two-pc\Board.cpp /FeLC-Board.exe /link /SUBSYSTEM:WINDOWS
Copy-Item LC-Board.exe LC-Board-Host.exe
$bytes = [byte[]]::new(1048576)
for ($i=0; $i -lt 256; $i++) { $bytes[$i] = $i }
for ($n=256; $n -lt $bytes.Length; $n*=2) { [Array]::Copy($bytes,0,$bytes,$n,$n) }
[IO.File]::WriteAllBytes((Join-Path (Get-Location) 'LC-012-sample.bin'),$bytes)
~~~

1. Put the sample beside each board. Run LC-Board-Host.exe on the physical PC and LC-Board.exe in the VM. The PC board stays on top so its controls remain visible when the console is active.
2. Connect with Local Connect. On the host, choose **Wide motion**, wait at least five minutes and return to **Compact**. The animated number tracks elapsed time at 60 ticks per second. Read actual rates in **Settings → Last session** on both endpoints after disconnecting. Count the session average separately from the best five seconds.
3. Start another session. Use the viewer's **Window** control. Click **Test click** inside the remote picture and check the actual host tally. Test wheel input and editing in the blank field. Use independent desktops for typing and shortcuts so a nested console cannot feed keystrokes back to itself. For the separate function key check, select **Test F8 (60s)** on the PC board, press F8 on the controller and look for **PASS F8** on the PC. The board unregisters this one shortcut on receipt, timeout or close. Compare **Input sent** on the viewer with **Input accepted** on the host. These flags confirm event handling. Check the target field separately for the intended text.
4. Choose **Copy Unicode** on one board. Choose **Check received** locally on the other board. Repeat with **Copy 1 MiB** and reverse both directions. A pass requires the Local Connect clipboard format and either the exact opposite endpoint text or a byte-for-byte match in the app's staging directory. Verify a final paste separately. Keep the session open until the paste finishes.
5. Stop from the host, then reconnect and disconnect from the viewer. Verify that the grant remains available. Close the boards. Do not include the boards or test data in a portable release.
