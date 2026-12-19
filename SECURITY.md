# Security and privacy

## Report a concern

Report security concerns privately through a verified Wyvern channel. Provide the client version, a short description and a sanitized reproduction using synthetic data where possible. Keep sensitive reports out of public issues and pull requests.

Never include a Wyvern token, game passphrase, session cookie, raw Game.log, memory dump, live location, or screenshot containing those values. If a client token was exposed, revoke it in My Telemetry. Regenerate an exposed game passphrase in Star Citizen.

## What leaves the PC

- The client uses the local Star Citizen feed on 127.0.0.1 and can read selected events from Game.log. The game passphrase is for the local game service. If remembered, it is protected for the current Windows user. The Wyvern client token is saved in Windows Credential Manager.
- Connecting verifies the Wyvern token against the hosted service. Sharing requires a separate confirmation. Review the current fields before starting. They can include player status, ship and shield readings, location, quantum route, and combat events derived locally from the game log.
- The client sends selected fields to the Wyvern service over HTTPS. Only authorized users can view the dashboard. Live display expiry is separate from database backup and security log retention.

## Connection tokens

A signed connection token includes readable upload and website addresses and a secret. Anyone who gets the token can read the address and use the credential until it expires or is revoked. Treat the entire token as a password. Do not paste it into online decoders.

The Windows sender verifies the signature with its bundled public key before contacting the HTTPS server. It rejects redirects and unsigned addresses. The server checks the credential on each request. An organization building its own client needs its own matching signing key and public verification key. Keep private keys on the issuing service.

## Secret checks

GitHub scans supported secret patterns and enables push protection. The Secret scan workflow also runs Gitleaks on pushes and pull requests, including checks for connection tokens and hardcoded runtime URLs. Workflow checks run after GitHub receives the commit. Review your staged diff before pushing. If a credential leaks, revoke or rotate it immediately, even if the commit is removed.

## Development

Use synthetic test data. Keep credentials, raw logs, private keys and generated packages outside version control. Never add production secrets to pull request workflows. Label unsigned previews clearly. Verify the expected publisher and timestamp before distributing signed builds.
