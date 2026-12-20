**v0.3.0 — Native Rust Edition (1:1 Port of v0.2.3)**

- **Pure-Rust native Windows x64 client (`Wyvern Telemetry.exe`)**: Full 1:1 port of the Star Citizen 5.0 gRPC telemetry reader, `Game.log` ship-loss and combat-credit parser, Ed25519 offline token verifier, HTTPS delta sender, dark-mode Win32 desktop UI, CLI (`wyvern-cli.exe`), and setup wizard (`Wyvern-Telemetry-Setup.exe`).
- **Zero external runtimes**: Runs entirely in-process with no bundled Node.js runtime, `.NET Framework`, or background PowerShell child processes (~5 MB portable ZIP vs ~80+ MB Node bundle, ~10× lower RAM footprint while Star Citizen is running).
- **Drop-in credential & storage compatibility**: Reads and writes the same Windows Credential Manager entry (`Wyvern.Telemetry.ClientToken`), DPAPI-encrypted registry passphrase (`HKCU\Software\Wyvern\Telemetry\GameTelemetryPassphrase`), and taskbar identity (`Wyvern.Telemetry.Client`).

**Unsigned preview.** Windows SmartScreen may show an unknown publisher warning. Keep Windows protections enabled and compare your download against `SHA256SUMS.txt` before running it.

Download `Wyvern-Telemetry-Setup.exe` to install, update, or uninstall. Close any running instance of Wyvern Telemetry first. For portable use, extract `Wyvern-Telemetry-Windows-x64.zip` into a dedicated folder.

[Setup instructions](https://github.com/lordryn/wyvern-telemetry-client#readme) · [Privacy policy](https://github.com/lordryn/wyvern-telemetry-client/blob/main/PRIVACY.md) · [Security policy](https://github.com/lordryn/wyvern-telemetry-client/blob/main/SECURITY.md)
