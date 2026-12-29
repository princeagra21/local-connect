# Use Local Connect on two Windows PCs

The **host** is the PC whose screen you want to see. The **controller** is the PC at your keyboard. Use the same Local Connect version on both PCs. [Download a Windows release](https://github.com/princeagra21/local-connect/releases), [build from source](BUILDING.md) or see the [Hinglish guide](../START-HERE.md).

## What the list means

| Section | What it shows | What to do |
| --- | --- | --- |
| Nearby | A computer replied to Local Connect discovery | Check its ID and choose **Pair** |
| Saved | Computers you have paired with | Double-click an online PC to connect |
| On your network | Devices Windows has seen on a local adapter | Open the app on the other computer and use **Check** to retry |
| Hyper-V | Addresses on a virtual switch | Identify the guest by its IP if Windows has no name |
| Other devices | Names that look like phones, printers or other equipment | Expand the group to inspect the list |

The connection label describes the interface on **your** PC. An Ethernet row can be a Wi-Fi laptop on the same LAN. Local names are hints. A sleeping laptop or a permanent virtual address can stay in the list, and an isolated client can be missing.

## Pair and connect

1. Choose **Quit app** from the old copy's tray menu. Use the setup EXE for your Windows account or the MSI for a machine-wide install. For portable use, extract the ZIP and run **Local-Connect-Portable.exe** from the same folder on each update. The installed and portable editions keep separate identities. Both PCs need WebView2 and an awake, unlocked desktop.
2. On each PC you want others to find, Windows Private networks start automatically. On a known office LAN marked Public, choose **Trust & remember** once. The app then listens for pairing requests and can share its PC name, public ID and endpoint on this LAN, including after restart. If Windows asks about this app, follow your office policy. The app checks rules automatically and leaves Windows settings alone. To stop using a remembered network, open **Settings → Forget LAN**.
3. Open **Devices** on the controller and wait a few seconds. Choose **Pair** beside the intended computer in **Nearby**. Check the displayed ID against **My ID** on that computer. Verify all eight digits on the two screens. Deny any unexpected or mismatched request. **Add Device → Find PCs** and **ID + IP** remain available as fallbacks. The typed ID remains valid after the QR closes in five minutes.
4. After verification select **Codes match** on the controller and **Allow future access** locally on the host. Both actions must complete within one minute. The grant is directional. Use **My ID → Who can access this computer → Revoke** on the host to withdraw it. Removing an outgoing shortcut requests removal of that exact grant on the peer.
5. Double-click an Online row or select it and press Enter. Hover over the small arrow halfway down the left edge or click it. Press Esc to close the menu. Use Ctrl+Alt+Shift+M to minimize, Ctrl+Alt+Shift+F for window mode or full screen, and Ctrl+Alt+Shift+Q to disconnect. The **Sharing** badge starts near the lower right. Drag its dots or label from either PC. On the host, hover over the label to see who has control. **Stop** on the host ends the session and keeps the grant. **Pause incoming access** also blocks new sessions.
6. Copy fresh text or ordinary files after the session starts. New eligible clipboard content on either PC is shared during the session, including local copies outside the viewer. File data is transferred to a temporary directory before pasting. Wait for the ready message, then paste in Explorer. Finish the paste before copying anything else or disconnecting. Excluded clipboard formats, directories, links, mapped drives, and rich text are unsupported.
7. Closing Devices hides it in the tray after a one-time explanation. Open the app from its tray icon. The portable version omits startup registration. Choose **Quit app** to end all activity.

## Checking smoothness and transfers

After disconnecting, open **Settings → Last session** on both computers. Compare frames sent on the host with frames displayed in the viewer. The average includes idle time, when the app skips unchanged screens. Use a continuous moving scene to compare performance. The second rate covers the busiest five seconds of motion. A resolution or codec change starts a new measurement.

The text and file counters show successful clipboard publications and acknowledgements. Confirm the final paste separately. These counters stay in memory until the next session or exit. A Hyper-V enhanced session may also synchronize its own clipboard. Test with sample data and confirm the Local Connect counters on both sides.

## Switch between PCs

Select **Minimize** to work locally. The session stays connected, including both clipboards. Copy a file locally, choose **Show** in Devices or restore the viewer from the taskbar, then paste into an Explorer folder after the transfer finishes. Disconnect before copying sensitive information. A drag across the arrow stays with the remote application.

For a first test, use **Ctrl+C** on a small text file in Downloads after both PCs are connected. Wait for **Files ready**, open the destination folder in File Explorer and press **Ctrl+V**. Repeat in the reverse direction. If you pressed paste during transfer, press it again when ready. If the clipboard changed or another program blocked sharing, copy the file again in Explorer. Keep the session open until Windows finishes pasting.

## Locked computers

Locking either PC ends the Local Connect session. Double-click a saved **Locked** PC and unlock it locally. When it reports Online, choose **Connect**. A protected desktop or a disconnected user session may also appear locked.

If your organization already permits Windows Remote Desktop, choose **Open Remote Desktop** to start a separate Windows sign-in. Local Connect verifies the saved device and its local IP again. Windows handles the separate RDP connection. Confirm the destination and its certificate before entering credentials. The host needs [a supported Windows edition, RDP enabled and an authorized account](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/remotepc/remote-desktop-allow-access). Windows Home cannot host RDP. The Local Connect menu, clipboard and Stop button apply only to Local Connect sessions.

## Troubleshooting

- **Ethernet · incoming off** means the app cannot receive requests there, even if Hyper-V is active. In **My ID** check the receiving PC’s physical adapter and ensure incoming access is unpaused. Keep public hotspots off. The Hyper-V Default Switch usually has its own subnet.
- **No matching reply** means that no matching Local Connect service replied on the selected interface. Check **My ID → Wi-Fi → Listening** on the laptop. With automatic discovery enabled the open list updates as new replies arrive. To try one address, leave **Device ID** blank, type the IPv4 address of the laptop in **Local IP**, and click **Find by IP**. Compare the returned ID before pairing. Direct lookup can work when multicast and broadcast are filtered. It still needs a reachable listener. Check that the two IPs are in the same private subnet and that the network permits traffic between clients. Guest Wi-Fi and separate VLANs may prevent a connection.
- **PC found, but the secure session failed** indicates a different stage. Use **My ID → Check firewall** on the host. Have IT check the current executable path, profile and scope on the trusted subnet. UDP 47182 carries lookup and QUIC normally uses UDP 47181. Check the actual session port displayed while listening. DNS-SD also uses UDP 5353. Do not disable the firewall or forward router ports.
- A saved computer listed as **Nearby** can be double-clicked to verify the newly discovered address. If a saved PC is **Offline**, double-click it and check the **Reconnect** address against its current **My ID**. A changed address still requires the same verified identity.
- **Access removed** or **Check identity** requires checking the ID locally, removing the stale shortcut and pairing again. An offline removal stays queued until the old host acknowledges it.
- Windows protected surfaces, elevated apps and desktop switches may block input or end the session. See [locked computers](#locked-computers).
- **Storage failure** on startup can indicate an unreadable DPAPI key or a different Windows account. Return to the original profile. Do not copy identity databases between PCs. Uninstall with data removal intentionally loses this identity, labels and grants. Pairing will then be required again. Revoke any outstanding old grants at the other computers.
- For an installed copy, use Windows **Installed apps** to uninstall. Turn off launch at startup in the app first. The EXE uninstaller can also remove application data. Upgrade and uninstall behavior still need clean-profile testing.
