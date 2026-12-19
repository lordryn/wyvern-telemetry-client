# Code signing policy

The current Windows preview is unsigned. SignPath has not approved this project. SHA-256 checksums help detect corrupted downloads but cannot establish publisher identity.

## Responsibilities

[eggmastadev](https://github.com/eggmastadev) maintains the client, reviews external contributions and approves releases. Contributors with repository write or signing access must use multi-factor authentication. Changes from outside contributors require maintainer review, including changes to workflows and build scripts.

## Release process

Build from a reviewed commit using the Windows workflow. Test the packaged application, installer and removal path. Check the product name, matching version, package contents and hashes before publishing. Each future signing request requires manual approval. Only project-owned executables may be submitted for signing. Keep upstream signatures intact.

If accepted into the Foundation program, add the provider attribution and verify the expected publisher and timestamp on both executables before publishing a signed release.

See the [privacy policy](PRIVACY.md) and [security reporting instructions](SECURITY.md).
