**New in v0.2.2**

- Enable Game Telemetry Debug Info to share your game shard name and ID. Matching dots group players on the same shard. Hover over a dot to see the shard. Game Telemetry Actions can stay off.
- Player-owned ship destructions now appear separately from actor kills. The dashboard shows the alert for 15 seconds and keeps it in combat history. Only counts are sent. A destroyed ship does not confirm an occupant died.
- The Account tab and README include updated game setup instructions.

Wyvern Telemetry is a Windows x64 companion for Star Citizen 5.0. Preview game readings locally and opt in to share player, ship, location and combat updates with authorized dashboard viewers. Sharing requires an eligible account and a signed connection token (`wvn2.` or `wvn3.`). Legacy 4.10.3 feeds and unrouted tokens are unsupported.

**Unsigned preview.** Windows may show an unknown publisher warning. Keep protections enabled. Compare the download with SHA256SUMS.txt before running it.

Download Wyvern-Telemetry-Setup.exe for installation, update or removal. Close the previous version first. For portable use, extract the entire Windows x64 ZIP to a new folder. Keep the runtime and scripts together. Follow the [game setup steps](https://github.com/eggmastadev/wyvern-telemetry-client#connect-star-citizen-50) to enable local telemetry and Debug Info, then enter your game passphrase in Account.

[Verify the GitHub build attestations](https://github.com/eggmastadev/wyvern-telemetry-client#verify-official-downloads) for the installer or portable ZIP. You can also [build locally](https://github.com/eggmastadev/wyvern-telemetry-client#build-and-install-locally) from a Git checkout by double-clicking **Build and Install.cmd**. Windows publisher warnings can still appear.

[Setup instructions](https://github.com/eggmastadev/wyvern-telemetry-client#readme) · [Privacy policy](https://github.com/eggmastadev/wyvern-telemetry-client/blob/main/PRIVACY.md) · [Code signing policy](https://github.com/eggmastadev/wyvern-telemetry-client/blob/main/CODE_SIGNING.md)
