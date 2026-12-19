**v0.2.3 hotfix — Ship destruction alerts**

- **Target Neutralized** now shows the destroyed ship class when available. Dashboard alerts and combat history omit the credited player’s name and running total.
- The client sends the class for a single credited destruction when the server supports it. It omits the target owner, driver and ship instance ID. A destroyed ship does not confirm a player death.

Wyvern Telemetry is a Windows x64 companion for Star Citizen 5.0. Preview game readings locally and opt in to share player, ship, location and combat updates with authorized dashboard viewers. Sharing requires an eligible account and a signed connection token (`wvn2.` or `wvn3.`). Legacy 4.10.3 feeds and unrouted tokens are unsupported.

**Unsigned preview.** Windows may show an unknown publisher warning. Keep protections enabled. Compare the download with SHA256SUMS.txt before running it.

Download Wyvern-Telemetry-Setup.exe for installation, update or removal. Close the previous version first. For portable use, extract the entire Windows x64 ZIP to a new folder. Keep the runtime and scripts together. Follow the [game setup steps](https://github.com/eggmastadev/wyvern-telemetry-client#connect-star-citizen-50) to enable local telemetry and Debug Info, then enter your game passphrase in Account.

[Verify the GitHub build attestations](https://github.com/eggmastadev/wyvern-telemetry-client#verify-official-downloads) for the installer or portable ZIP. You can also [build locally](https://github.com/eggmastadev/wyvern-telemetry-client#build-and-install-locally) from a Git checkout by double-clicking **Build and Install.cmd**. Windows publisher warnings can still appear.

[Setup instructions](https://github.com/eggmastadev/wyvern-telemetry-client#readme) · [Privacy policy](https://github.com/eggmastadev/wyvern-telemetry-client/blob/main/PRIVACY.md) · [Code signing policy](https://github.com/eggmastadev/wyvern-telemetry-client/blob/main/CODE_SIGNING.md)
