# Wyvern Telemetry privacy policy

Sharing is off at startup. You can use the local preview without connecting a Wyvern account. Setup installs files under your Windows account and adds a Start menu shortcut. It does not change game settings.

## Local data

The client reads the local Star Citizen game feed and selected Game.log events. The game passphrase stays on this PC. If remembered, it is encrypted for your Windows account. The client does not upload the raw log or issue game actions.

## Connections

Connecting or opening the app with a saved token can contact the HTTPS service identified by your token to check your account. The token is stored in Windows Credential Manager. The service receives your credential and normal connection information such as your IP address. Opening the website uses your browser.

Choosing **Check for updates** contacts GitHub with the client version and normal connection information such as your IP address. The check sends no account token, game passphrase or readings. Downloads open in your browser. The client does not install updates automatically.

## Optional sharing

Review the fields and audience before confirming Start sharing. Authorized dashboard viewers can associate your account with player condition, movement, location, game shard name and ID, ship systems, quantum route, and combat events. The client counts actor kills and player-owned vehicle destructions separately in the game log. The client shares counts and, for a single vehicle destruction, the ship class when available. It omits the target owner, driver and instance ID. A destroyed vehicle does not confirm a player death. The hosted service processes readings to display live status and notifications.

Stop sharing or close the app to stop sending. Unrefreshed readings expire from the live dashboard after 30 seconds. Display expiry does not erase security logs or backups. Ask your dashboard operator about server retention, access, or deletion.

## Your controls

Leave sharing off to keep readings local. Remove saved credentials through the app or the setup wizard. Revoke the token in My Telemetry to invalidate it on the service. Regenerate the game passphrase in Star Citizen to replace it. Contact the maintainer through a verified private channel for privacy concerns. Never post tokens, logs, or passphrases in public issues.
