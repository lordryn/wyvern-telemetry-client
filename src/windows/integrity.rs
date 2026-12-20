use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const LEGACY_TREES: &[&str] = &["runtime", "windows", "preview", "protocol", "node_modules"];
pub const LEGACY_REQUIRED: &[&str] = &[
    "runtime/node.exe",
    "windows/Client-Token.ps1",
    "windows/ShipLoss.ps1",
    "preview/game.mjs",
    "protocol/cockpit.cjs",
    "protocol/client-token.cjs",
    "package.json",
    "package-lock.json",
    "Wyvern Telemetry.exe.config",
];

pub const RUST_RELEASE_TREES: &[&str] = &["docs"];
pub const RUST_RELEASE_REQUIRED: &[&str] = &[
    "wyvern-cli.exe",
    "docs/LICENSE",
    "docs/PRIVACY.md",
    "docs/CODE_SIGNING.md",
    "docs/SECURITY.md",
];

const EMBEDDED_MANIFEST: &str = include_str!(env!("WYVERN_EMBED_MANIFEST_PATH"));

pub fn is_reparse_point(path: &Path) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        let meta = fs::symlink_metadata(path)
            .map_err(|_| format!("Missing or inaccessible path: {}", path.display()))?;
        Ok((meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
    }
    #[cfg(not(windows))]
    {
        let meta = fs::symlink_metadata(path)
            .map_err(|_| format!("Missing or inaccessible path: {}", path.display()))?;
        Ok(meta.file_type().is_symlink())
    }
}

pub fn reject_link(path: &Path) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|_| "A release file is missing.".to_string())?;
    if is_reparse_point(path)? {
        return Err("Release contains a linked path.".to_string());
    }
    Ok(meta)
}

pub fn verify_installed_release() -> Result<(), String> {
    if EMBEDDED_MANIFEST.trim().is_empty() {
        return Err("Release manifest is missing.".to_string());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = exe
        .parent()
        .ok_or_else(|| "Could not locate installation folder.".to_string())?;
    verify_with_rules(root, EMBEDDED_MANIFEST, RUST_RELEASE_REQUIRED, RUST_RELEASE_TREES)
}

/// Exact port of `ReleaseIntegrity.Verify(root, manifest)` for standard tree manifests.
pub fn verify_legacy_manifest(root: &Path, manifest_text: &str) -> Result<(), String> {
    verify_with_rules(root, manifest_text, LEGACY_REQUIRED, LEGACY_TREES)
}

pub fn verify_with_rules(
    root: &Path,
    manifest_text: &str,
    required: &[&str],
    trees: &[&str],
) -> Result<(), String> {
    let text = manifest_text.strip_prefix('\u{feff}').unwrap_or(manifest_text);
    let mut expected: HashMap<String, String> = HashMap::new();

    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let Some(delim) = line.find('|') else {
            return Err("Invalid release manifest.".to_string());
        };
        if delim != 64 {
            return Err("Invalid release manifest.".to_string());
        }
        let digest = &line[..64];
        let rel = &line[65..];
        if !digest.chars().all(|c| c.is_ascii_hexdigit()) || rel.is_empty() {
            return Err("Invalid release manifest.".to_string());
        }
        let key = rel.to_ascii_lowercase();
        if expected.insert(key, digest.to_ascii_lowercase()).is_some() {
            return Err("Invalid release manifest.".to_string());
        }
    }

    for &req in required {
        if !expected.contains_key(&req.to_ascii_lowercase()) {
            return Err("Release manifest is incomplete.".to_string());
        }
    }

    reject_link(root)?;

    for &req in required {
        if !req.contains('/') {
            verify_file(&root.join(req), req, &mut expected)?;
        }
    }

    for &tree in trees {
        verify_tree(&root.join(tree), tree, &mut expected)?;
    }

    if !expected.is_empty() {
        return Err("A release file is missing.".to_string());
    }
    Ok(())
}

fn verify_tree(
    dir: &Path,
    relative: &str,
    expected: &mut HashMap<String, String>,
) -> Result<(), String> {
    reject_link(dir)?;
    let entries = fs::read_dir(dir).map_err(|_| "A release file is missing.".to_string())?;
    for entry_res in entries {
        let entry = entry_res.map_err(|_| "A release file is missing.".to_string())?;
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        let child_rel = format!("{relative}/{file_name}");
        let meta = reject_link(&path)?;
        if meta.is_dir() {
            verify_tree(&path, &child_rel, expected)?;
        } else {
            verify_file(&path, &child_rel, expected)?;
        }
    }
    Ok(())
}

fn verify_file(
    path: &Path,
    relative: &str,
    expected: &mut HashMap<String, String>,
) -> Result<(), String> {
    let key = relative.to_ascii_lowercase();
    let Some(expected_digest) = expected.get(&key).cloned() else {
        return Err("Unexpected release file.".to_string());
    };
    reject_link(path)?;
    let bytes = fs::read(path).map_err(|_| "A release file is missing.".to_string())?;
    let actual = hex::encode(Sha256::digest(&bytes));
    if !actual.eq_ignore_ascii_case(&expected_digest) {
        return Err("A release file has changed.".to_string());
    }
    expected.remove(&key);
    Ok(())
}
