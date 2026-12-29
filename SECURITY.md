# Security and access

Local Connect is a Windows remote desktop preview for computers you own or have permission to use on a trusted network. An approved controller can interact with applications as the signed-in user. The pairing protocol is project-specific and has not received an independent security audit.

## Before you pair

- Confirm the other PC's ID in **My ID**. Compare the eight digits on both screens and decline any unexpected request. Names and addresses in the discovery list are only hints.
- **Allow future access** saves permission in one direction. **Stop** ends the current session. **Pause incoming access** blocks new sessions. To remove a saved permission on the host, use **My ID → Who can access this computer → Revoke**.
- Local Connect requires an interactive, unlocked desktop. Locking the host interrupts access. The app has no pre-login service or public internet relay.
- Keep firewall protections enabled. On a network Windows identifies as Public, use **Trust & remember** only for a network you recognize and control. Check the executable path and profile with your administrator if incoming traffic is blocked.

## What travels over the network

A saved locked PC offers a separate Windows Remote Desktop sign-in. Local Connect checks the saved grant, the displayed address and a new authenticated Locked reply before starting the Windows client. Windows handles the RDP certificate and login independently. Verify the RDP destination before entering credentials. The app never enables RDP, receives credentials or controls the Windows secure desktop. Revoking a Local Connect grant does not change Windows account permissions.

On enabled interfaces the app can advertise the PC name, public ID, certificate and local endpoint. While the Devices window is open, automatic discovery can query local peers even when incoming access is off. On trusted, directly connected Ethernet and Wi-Fi subnets with 254 or fewer usable addresses, it can send local echo requests to refresh the Windows neighbor table. Turn this feature off in **Settings → Find nearby PCs automatically**.

After pairing, desktop video, input and clipboard transfers use a QUIC session protected by TLS. Both computers can share newly copied text and files while connected. Do not copy passwords or sensitive files during a session. Files can be staged on the receiver before you paste them. See [implementation notes](DESIGN.md) for storage, trust and cleanup behavior.

Protect the original Windows account and local app data. Do not copy the identity database to another PC or include it in a support bundle.

## Report a security issue

Use **Security → Report a vulnerability** in the [repository](https://github.com/princeagra21/local-connect/security) if private reporting is available. If it is unavailable, ask [the maintainer](https://github.com/princeagra21) for a private contact channel. Keep technical details and sensitive evidence out of public issues.

Include the affected version, Windows build, intended permissions, observed impact and a minimal reproduction using disposable test accounts.
