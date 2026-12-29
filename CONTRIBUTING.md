# Contributing to Local Connect

A useful first contribution is a reproducible Windows test. Reports about a wired PC and a Wi-Fi laptop, Hyper-V switching, display scaling or keyboard layouts are especially helpful.

## Report a bug

Search [existing issues](https://github.com/princeagra21/local-connect/issues) and include the following details for a new report.

- Local Connect version on each PC, Windows edition and whether each app is portable or installed.
- The network path in general terms, such as Ethernet to Wi-Fi or host to Hyper-V guest.
- The last step that worked. Include whether the host showed **Listening** and whether the controller showed **On your network**, **Nearby** or **Saved**.
- Minimal reproduction steps, what happened and what you expected.

Replace real addresses and computer names with examples. Keep device IDs, QR codes, pairing digits, saved profiles, clipboard content, private screens and raw logs out of public reports. Use the [security reporting process](SECURITY.md#report-a-security-issue) for sensitive problems.

## Send a change

1. Fork the project and create a focused branch from `main`.
2. Follow the [Windows build guide](docs/BUILDING.md) and run the relevant tests. Include a regression test for a bug fix where possible.
3. For UI changes, check narrow windows and both color schemes. Use sample data for screenshots. Regenerate the README images only when the screens they show have changed.
4. For discovery or session changes, test with computers you control. Keep automatic discovery separate from pairing and preserve the host's ability to deny, stop and revoke.
5. Open a pull request explaining the user-visible change, test environment, checks completed and any tests still outstanding.

Keep binaries, generated output and local test evidence outside the source tree submitted for review. Contributions are covered by the project's [MIT License](LICENSE).
