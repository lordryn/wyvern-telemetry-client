# Wyvern Telemetry

A Windows desktop client for sharing Star Citizen telemetry on the Wyvern dashboard during events. Preview your readings locally, review what will be shared, and choose when to start or stop. The client reads the game feed and selected game log events. It does not issue game actions.

This repository contains the client, protocol definitions, synthetic fixtures and tests. Access to the hosted dashboard requires an eligible Wyvern account.

## Install or update

Download the **unsigned** Windows x64 setup from [Releases](https://github.com/eggmastadev/wyvern-telemetry-client/releases). Check its SHA-256 against the release checksums. Windows may warn that the publisher is unknown. Keep Windows protections enabled. Close any running client, open setup and choose Install or Update. You need a signed connection token beginning with `wvn3.` or `wvn2.` to connect. Older unrouted tokens only work in specially configured development builds.

## Uninstall

Close the client, reopen setup and choose **Uninstall**. This removes installed releases and the Start menu shortcut. Choose whether to remove the saved account token and game passphrase. To invalidate the account token, revoke it on My Telemetry. For portable copies, delete the extracted folder separately.

[Privacy policy](PRIVACY.md) · [Code signing policy](CODE_SIGNING.md) · [MIT license](LICENSE)

## Build and install locally

On Windows x64 with .NET Framework 4.8 and Windows PowerShell 5.1, [download the source ZIP](https://github.com/eggmastadev/wyvern-telemetry-client/archive/refs/tags/v0.2.1.zip) and extract the whole folder, or clone the repository. Double-click **Build and Install.cmd**. The wizard opens after all checks pass. Close any running client before choosing Install or Update.

The builder needs internet access. It downloads a pinned Node.js archive from nodejs.org, checks its SHA-256 and publisher, refreshes this checkout's node_modules from the lockfile and runs the client and installer tests. It leaves your system Node.js installation unchanged. Windows security policy can block downloaded scripts or unsigned apps. Keep protections enabled. If a downloaded script is blocked, use a trusted Git checkout where your policy permits it.

For a build without opening setup, run `& ".\Build and Install.cmd" -BuildOnly` in PowerShell. Outputs are under `windows\bin\unsigned-preview`.

## Verify official downloads

Starting with v0.2.1, the release workflow generates GitHub build attestations for the setup executable and portable ZIP. They identify the build workflow and source revision. Windows may still warn that the publisher is unknown. Local builds have their own hashes and do not receive GitHub attestations.

Use [GitHub CLI](https://cli.github.com/) from the download folder. Substitute your release tag if different.

```powershell
gh attestation verify .\Wyvern-Telemetry-Setup.exe --repo eggmastadev/wyvern-telemetry-client --signer-workflow eggmastadev/wyvern-telemetry-client/.github/workflows/preview.yml --source-ref refs/tags/v0.2.1
gh attestation verify .\Wyvern-Telemetry-Windows-x64.zip --repo eggmastadev/wyvern-telemetry-client --signer-workflow eggmastadev/wyvern-telemetry-client/.github/workflows/preview.yml --source-ref refs/tags/v0.2.1
```

If verification fails, check the file and release tag before running it. Version 0.2.0 predates attestations.

## Manual development build

Use Windows x64, Windows PowerShell 5.1, .NET Framework 4.8 and Node.js 24 x64. In Windows PowerShell, from the repository root, run

```powershell
npm.cmd ci --ignore-scripts --no-audit --no-fund
npm.cmd test
.\windows\Build-Pilot.ps1
& ".\windows\bin\Wyvern Telemetry.exe"
```

Keep the development executable in its build folder. The tests use fixtures and need no game session or Wyvern credentials. To see a synthetic payload without uploading anything, run `.\windows\Client-Token.ps1 -Action Preview`.

## Connect Star Citizen 5.0

The client requires the game's telemetry passphrase. No launcher changes or Windows startup flags are needed.

1. In Star Citizen's game options, enable **Game Telemetry** and set **Local Services Access** to **Local Only**. Game Telemetry Actions are unnecessary.
2. Copy the game telemetry passphrase into **Account** in the client. Select **Use passphrase**. Remembering the passphrase on this PC is optional.
3. Before sharing, **Overview** and **Local fields** preview the upload. While sharing, **Overview** and **Shared fields** show the last server-acknowledged values. Unavailable fields are hidden. Some readings depend on the game build, seat and ship.

## Share during an event

1. On your organization's website, sign in to **My Telemetry** and create a signed client token. New `wvn3.` tokens include the verified website address. Older `wvn2.` tokens can still upload without the website shortcut. If your site still issues older tokens, keep using the previous client until the site is updated.
2. Paste that token into **Account** and choose **Save token**. Once verified, choose **Open My Telemetry** to return to your personal page. The game passphrase and the Wyvern token are separate credentials.
3. Choose **Start sharing**, review the data and audience, then confirm. Use **Stop sharing** in the client or My Telemetry to stop. Closing the app also stops the sender.

The sender normally checks for changes every three seconds and sends a heartbeat when idle. Urgent player events can be sent sooner. Unrefreshed readings expire from the live dashboard after 30 seconds.

## Project layout

| Directory | Contents |
| --- | --- |
| [windows](windows/) | Desktop UI, credential handling, sender, installer and packaging |
| [preview](preview/) | Read-only game feed and location processing |
| [protocol](protocol/) | Shared data contracts and validation |
| [test](test/) and [fixtures](fixtures/) | Automated checks and synthetic examples |

See [security and privacy](SECURITY.md) before reporting a problem. [Release signing](windows/SIGNING.md) is separate from the local build. The Windows checks compile an unsigned test executable and do not publish downloads.
