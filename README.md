# Wyvern Telemetry

A Windows desktop client for sharing Star Citizen telemetry on the Wyvern dashboard during events. Preview your readings locally, review what will be shared, and choose when to start or stop. The client reads the game feed and selected game log events. It does not issue game actions.

This repository contains the client, protocol definitions, synthetic fixtures and tests. Access to the hosted dashboard requires an eligible Wyvern account.

## Install on Windows

1. Open [Wyvern Telemetry releases](https://github.com/eggmastadev/wyvern-telemetry-client/releases). Choose the **most recent version** at the top of the list, including a pre-release if it is newest.
2. Under **Assets**, download **Wyvern-Telemetry-Setup.exe**. You only need this installer. Skip the portable ZIP and the source code downloads.
3. [Verify the download](#verify-official-downloads). Preview installers are unsigned and Windows may warn about an unknown publisher. Keep Windows protections enabled.
4. Open setup, leave **Open after setup** checked and choose **Install**. Next time, open **Wyvern Telemetry** from Start. No terminal, Git or separate Node.js installation is needed.

Next, [connect Star Citizen](#connect-star-citizen-50) and [save your Wyvern token](#share-during-an-event). Sharing stays off until you start it.

## Update

1. Go to **Account → Client updates → Check for updates**. This checks GitHub on demand and includes previews. If your version lacks this button, use [Releases](https://github.com/eggmastadev/wyvern-telemetry-client/releases).
2. If a newer version is available, click **Download**. Your browser saves the setup file. [Verify it](#verify-official-downloads).
3. Stop sharing, close Wyvern Telemetry, open the downloaded setup and choose **Update**. Compatible saved credentials are retained. No uninstall is needed.

The client does not silently install updates. To stay on locally built software, follow the [source build steps](#build-and-install-locally) for the new tag instead.

## Uninstall

Close the client, reopen setup and choose **Uninstall**. This removes installed releases and the Start menu shortcut. Choose whether to remove the saved account token and game passphrase. To invalidate the account token, revoke it on My Telemetry. For portable copies, delete the extracted folder separately.

[Privacy policy](PRIVACY.md) · [Code signing policy](CODE_SIGNING.md) · [MIT license](LICENSE)

## Build and install locally

Use a Windows x64 PC with .NET Framework 4.8, Windows PowerShell 5.1 and internet access. The build downloads a temporary Node.js toolchain, checks its SHA-256 and publisher, installs the locked dependencies and runs the client and setup tests.

1. Install [Git for Windows](https://git-scm.com/download/win) with its default options. Open a **new** PowerShell window.
2. Pick a tag from [Releases](https://github.com/eggmastadev/wyvern-telemetry-client/releases). The example builds the published v0.2.3 source. For another version change the first line. Use a fresh folder each time.

   ```powershell
   $tag = 'v0.2.3'
   $folder = Join-Path $HOME "Wyvern-source-$tag"
   git clone --depth 1 --single-branch --branch $tag https://github.com/eggmastadev/wyvern-telemetry-client.git $folder
   if ($LASTEXITCODE -eq 0) { explorer.exe $folder }
   ```

3. In the folder that opens, double-click **Build and Install.cmd**. Leave its terminal open through all five stages. To build your own changes, edit this Git checkout before running the launcher.
4. When setup opens, close the running client and choose **Install** or **Update**. After setup you can launch from Start without a terminal.

**Build without installing** Open PowerShell in the checkout folder and run `& ".\Build and Install.cmd" -BuildOnly`. The setup file, portable ZIP and checksums are in `windows\bin\unsigned-preview`. The build refreshes this checkout's `node_modules` and leaves your system Node.js installation unchanged.

**If Windows blocks Build-Local.ps1** The original v0.2.1 browser ZIP can trigger this error. Follow the Git steps above. Keep the execution policy unchanged. If your organization requires signed scripts, contact its administrator.

**Source ZIP behavior** The v0.2.3 launcher uses a standard Git for Windows installation to fetch a separate copy of the pinned v0.2.3 release under `%LOCALAPPDATA%\WyvernBuilds`. It checks the Git tree of all files except the launcher itself against a pinned hash before checkout. This builds the published version and excludes ZIP edits. The original v0.2.1 ZIP predates that fix.

## Verify official downloads

Starting with v0.2.1, the release workflow generates GitHub build attestations for the setup executable and portable ZIP. They identify the build workflow and source revision. Windows may still warn that the publisher is unknown. Local builds have their own hashes and do not receive GitHub attestations.

Use [GitHub CLI](https://cli.github.com/) from the download folder. Substitute your release tag if different.

```powershell
gh attestation verify .\Wyvern-Telemetry-Setup.exe --repo eggmastadev/wyvern-telemetry-client --signer-workflow eggmastadev/wyvern-telemetry-client/.github/workflows/preview.yml --source-ref refs/tags/v0.2.3
gh attestation verify .\Wyvern-Telemetry-Windows-x64.zip --repo eggmastadev/wyvern-telemetry-client --signer-workflow eggmastadev/wyvern-telemetry-client/.github/workflows/preview.yml --source-ref refs/tags/v0.2.3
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

## Native Rust edition (1:1 port)

This fork adds a native Windows x64 Rust implementation (`src/`, `tests/`, `Cargo.toml`) with full 1:1 protocol, gRPC, `Game.log`, credential storage, desktop UI, CLI, and setup wizard parity—eliminating the external Node.js, `.NET Framework`, and PowerShell runtime dependencies.

```powershell
# Run the offline unit, integration, and mock gRPC test suite
cargo test

# Build development binaries into windows\bin\ ("Wyvern Telemetry.exe" and "wyvern-cli.exe")
.\windows\Build-Rust.ps1
& ".\windows\bin\Wyvern Telemetry.exe"

# Check synthetic offline preview via CLI
.\windows\bin\wyvern-cli.exe token -Action Preview

# Build and verify the standalone unsigned release ZIP, setup wizard, and SHA256SUMS.txt
.\windows\Package-Rust.ps1 -UnsignedPreview
.\windows\Test-RustPackage.ps1
```

## Connect Star Citizen 5.0

The client requires the game's telemetry passphrase. No launcher changes or Windows startup flags are needed.

1. In Star Citizen, open **Options > COMMS, FOIP, VR & HEAD TRACKING** and scroll to the bottom.
2. Set **Local Services Access** to **Local Only**.
3. Set **Game Telemetry** to **Yes**.
4. Set **Game Telemetry Debug Info** to **Yes**. Leave **Game Telemetry Actions** set to **No**.
5. Select **Game Telemetry Passphrase** to copy it. In Wyvern Telemetry, open **Account**, paste it into the game passphrase field and select **Use passphrase**. Saving it on this PC is optional.
6. Join a server and check **Local fields** for the shard name or ID. If you regenerate the game passphrase, repeat step 5.

Before sharing, **Overview** and **Local fields** preview the upload. While sharing, **Overview** and **Shared fields** show the last server-acknowledged values. Unavailable fields are hidden. Some readings depend on the game build, seat and ship.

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
