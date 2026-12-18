# Windows release signing

An individual public certificate identifies a person. If a person must stay private, use a validated organization profile and inspect the certificate details before distribution. The build can check a name. It cannot rename a publisher or remove information from a certificate.

1. Set up [Microsoft Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart) with a validated Public Trust profile. Grant the build identity the certificate profile signer role on that profile only.
2. Install the [Microsoft SignTool integration](https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations), including the x64 Windows SDK tool, its runtime prerequisites and the Azure signing library. Authenticate to Azure outside this repo.
3. Create a local metadata.json outside the checkout with Endpoint, CodeSigningAccountName and CertificateProfileName from that account. Keep credentials out of this file. Use the regional HTTPS endpoint from Microsoft.
4. Set the following PowerShell variables to the corresponding local files and the **exact approved certificate name**. From the repo root run

```powershell
.\windows\Package-Pilot.ps1 -NodePath $nodeExe -ArtifactMetadata $metadataJson -SignToolPath $signToolExe -SigningLibrary $dlibDll -ExpectedPublisher $approvedPublisher
```

Both signing methods accept -ExpectedPublisher. When supplied it blocks promotion to windows/bin/release if the signer's simple name differs. It does not change what the CA issues. The script signs and checks the client before packaging it, then signs and checks the installer. Verify the certificate subject and publisher in Windows file properties on both executables before publishing a release. The outer ZIP is covered by the checksum file. Only distribute the intended new build after a successful run. An older release may still exist after a failure.

Use -DevelopmentBuild only for local unsigned testing. Never ask testers to trust a private root certificate or disable Windows protections.
