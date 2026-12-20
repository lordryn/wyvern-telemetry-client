use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=windows/wyvern.ico");
    println!("cargo:rerun-if-changed=windows/PilotApp.manifest");
    println!("cargo:rerun-if-changed=windows/wyvern-mark.png");
    println!("cargo:rerun-if-changed=PRIVACY.md");
    println!("cargo:rerun-if-env-changed=WYVERN_RELEASE_MANIFEST");
    println!("cargo:rerun-if-env-changed=WYVERN_PACKAGE_ZIP");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    let release_manifest = env::var("WYVERN_RELEASE_MANIFEST")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .unwrap_or_else(|| {
            let empty = out_dir.join("empty_release_manifest.sha256");
            fs::write(&empty, b"").expect("write empty manifest");
            empty
        });
    println!(
        "cargo:rustc-env=WYVERN_EMBED_MANIFEST_PATH={}",
        release_manifest.display()
    );

    let package_zip = env::var("WYVERN_PACKAGE_ZIP")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .unwrap_or_else(|| {
            let empty = out_dir.join("empty_package.zip");
            fs::write(&empty, b"").expect("write empty zip");
            empty
        });
    println!(
        "cargo:rustc-env=WYVERN_EMBED_PACKAGE_PATH={}",
        package_zip.display()
    );

    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.3.0".to_string());
    let ver_parts: Vec<u32> = pkg_ver
        .split('.')
        .take(3)
        .map(|s| s.parse::<u32>().unwrap_or(0))
        .collect();
    let (maj, min, pat) = (
        *ver_parts.first().unwrap_or(&0),
        *ver_parts.get(1).unwrap_or(&3),
        *ver_parts.get(2).unwrap_or(&0),
    );

    let ico_bytes = fs::read(manifest_dir.join("windows/wyvern.ico")).expect("read wyvern.ico");
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "msvc" {
        let xml_manifest = fs::read(manifest_dir.join("windows/PilotApp.manifest"))
            .expect("read PilotApp.manifest");
        let res_bytes = build_win32_res_file(&ico_bytes, Some(&xml_manifest), (maj, min, pat));
        let res_path = out_dir.join("wyvern_resources.res");
        fs::write(&res_path, res_bytes).expect("write wyvern_resources.res");
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    } else {
        let coff = build_win64_resource_coff(&ico_bytes, (maj, min, pat));
        let obj_path = out_dir.join("wyvern_resources.o");
        fs::write(&obj_path, coff).expect("write wyvern_resources.o");
        println!("cargo:rustc-link-arg-bins={}", obj_path.display());
    }
}

#[derive(Clone)]
struct ResourceItem {
    type_id: u16,
    name_id: u16,
    lang_id: u16,
    data: Vec<u8>,
}

fn parse_ico_resources(ico: &[u8]) -> Vec<ResourceItem> {
    assert!(ico.len() >= 6, "invalid ICO header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(reserved == 0 && ico_type == 1 && count > 0, "invalid ICO");

    let mut items = Vec::with_capacity(count + 1);
    let mut group_dir = Vec::with_capacity(6 + count * 14);
    group_dir.extend_from_slice(&ico[0..6]);

    for i in 0..count {
        let entry_off = 6 + i * 16;
        let entry = &ico[entry_off..entry_off + 16];
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let icon_id = (i + 1) as u16;

        group_dir.extend_from_slice(&entry[0..12]);
        group_dir.extend_from_slice(&icon_id.to_le_bytes());

        items.push(ResourceItem {
            type_id: 3, // RT_ICON
            name_id: icon_id,
            lang_id: 0x0409,
            data: ico[image_off..image_off + bytes_in_res].to_vec(),
        });
    }

    items.push(ResourceItem {
        type_id: 14, // RT_GROUP_ICON
        name_id: 1,
        lang_id: 0x0409,
        data: group_dir,
    });

    items
}

fn push_utf16z(buf: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn build_version_block(
    key: &str,
    value: &[u8],
    value_is_text: bool,
    children: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    let val_len = if value_is_text {
        (value.len() / 2) as u16
    } else {
        value.len() as u16
    };
    out.extend_from_slice(&val_len.to_le_bytes());
    out.extend_from_slice(&(if value_is_text { 1u16 } else { 0u16 }).to_le_bytes());
    push_utf16z(&mut out, key);
    align4(&mut out);
    if !value.is_empty() {
        out.extend_from_slice(value);
        align4(&mut out);
    }
    for child in children {
        align4(&mut out);
        out.extend_from_slice(child);
    }
    let total_len = out.len() as u16;
    out[0..2].copy_from_slice(&total_len.to_le_bytes());
    out
}

fn build_string_entry(key: &str, val: &str) -> Vec<u8> {
    let mut val_utf16 = Vec::new();
    push_utf16z(&mut val_utf16, val);
    build_version_block(key, &val_utf16, true, &[])
}

fn build_vs_version_info((maj, min, pat): (u32, u32, u32)) -> Vec<u8> {
    let ver_quad = format!("{maj}.{min}.{pat}.0");
    let mut fixed = Vec::with_capacity(52);
    fixed.extend_from_slice(&0xFEEF04BDu32.to_le_bytes());
    fixed.extend_from_slice(&0x00010000u32.to_le_bytes());
    fixed.extend_from_slice(&((maj << 16) | (min & 0xFFFF)).to_le_bytes());
    fixed.extend_from_slice(&((pat << 16)).to_le_bytes());
    fixed.extend_from_slice(&((maj << 16) | (min & 0xFFFF)).to_le_bytes());
    fixed.extend_from_slice(&((pat << 16)).to_le_bytes());
    fixed.extend_from_slice(&0x3Fu32.to_le_bytes());
    fixed.extend_from_slice(&0u32.to_le_bytes());
    fixed.extend_from_slice(&0x00040004u32.to_le_bytes());
    fixed.extend_from_slice(&0x00000001u32.to_le_bytes());
    fixed.extend_from_slice(&0u32.to_le_bytes());
    fixed.extend_from_slice(&0u32.to_le_bytes());
    fixed.extend_from_slice(&0u32.to_le_bytes());

    let strings = vec![
        build_string_entry("CompanyName", "Wyvern"),
        build_string_entry("FileDescription", "Wyvern Telemetry"),
        build_string_entry("FileVersion", &ver_quad),
        build_string_entry("InternalName", "Wyvern Telemetry"),
        build_string_entry("OriginalFilename", "Wyvern Telemetry.exe"),
        build_string_entry("ProductName", "Wyvern Telemetry"),
        build_string_entry("ProductVersion", &ver_quad),
    ];
    let string_table = build_version_block("040904B0", &[], true, &strings);
    let string_file_info = build_version_block("StringFileInfo", &[], true, &[string_table]);

    let translation = [0x09u8, 0x04, 0xB0, 0x04];
    let var_entry = build_version_block("Translation", &translation, false, &[]);
    let var_file_info = build_version_block("VarFileInfo", &[], true, &[var_entry]);

    build_version_block(
        "VS_VERSION_INFO",
        &fixed,
        false,
        &[string_file_info, var_file_info],
    )
}

/// Standard Win32 `.res` file builder for `x86_64-pc-windows-msvc` (`link.exe` / `cvtres.exe`).
fn build_win32_res_file(
    ico: &[u8],
    manifest: Option<&[u8]>,
    ver: (u32, u32, u32),
) -> Vec<u8> {
    let mut items = parse_ico_resources(ico);
    items.push(ResourceItem {
        type_id: 16,
        name_id: 1,
        lang_id: 0x0409,
        data: build_vs_version_info(ver),
    });
    if let Some(m) = manifest {
        items.push(ResourceItem {
            type_id: 24,
            name_id: 1,
            lang_id: 0x0409,
            data: m.to_vec(),
        });
    }

    let mut res = Vec::new();
    // 32-byte empty lead-in resource header required by Win32 .res format
    res.extend_from_slice(&0u32.to_le_bytes()); // DataSize = 0
    res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize = 32
    res.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]); // Type = 0
    res.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]); // Name = 0
    res.extend_from_slice(&[0u8; 16]);

    for item in items {
        align4(&mut res);
        res.extend_from_slice(&(item.data.len() as u32).to_le_bytes()); // DataSize
        res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize = 32 (ordinal Type & Name)
        res.extend_from_slice(&0xFFFFu16.to_le_bytes());
        res.extend_from_slice(&item.type_id.to_le_bytes());
        res.extend_from_slice(&0xFFFFu16.to_le_bytes());
        res.extend_from_slice(&item.name_id.to_le_bytes());
        res.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
        res.extend_from_slice(&0x0030u16.to_le_bytes()); // MemoryFlags (MOVEABLE | PURE)
        res.extend_from_slice(&item.lang_id.to_le_bytes()); // LanguageId
        res.extend_from_slice(&0u32.to_le_bytes()); // Version
        res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        res.extend_from_slice(&item.data);
        align4(&mut res);
    }
    res
}

fn build_win64_resource_coff(ico: &[u8], ver: (u32, u32, u32)) -> Vec<u8> {
    let mut items = parse_ico_resources(ico);
    items.push(ResourceItem {
        type_id: 16,
        name_id: 1,
        lang_id: 0x0409,
        data: build_vs_version_info(ver),
    });

    items.sort_by_key(|r| (r.type_id, r.name_id, r.lang_id));

    let mut types: Vec<(u16, Vec<(u16, Vec<(u16, Vec<u8>)>)>)> = Vec::new();
    for item in items {
        if types.last().map(|t| t.0) != Some(item.type_id) {
            types.push((item.type_id, Vec::new()));
        }
        let names = &mut types.last_mut().unwrap().1;
        if names.last().map(|n| n.0) != Some(item.name_id) {
            names.push((item.name_id, Vec::new()));
        }
        names.last_mut().unwrap().1.push((item.lang_id, item.data));
    }

    let mut rsrc = Vec::new();
    let root_size = 16 + 8 * types.len();
    let mut type_dir_offsets = Vec::new();
    let mut cur = root_size;
    for (_, names) in &types {
        type_dir_offsets.push(cur);
        cur += 16 + 8 * names.len();
    }
    let mut name_dir_offsets = Vec::new();
    for (_, names) in &types {
        let mut sub = Vec::new();
        for (_, langs) in names {
            sub.push(cur);
            cur += 16 + 8 * langs.len();
        }
        name_dir_offsets.push(sub);
    }
    let mut data_entry_offsets = Vec::new();
    for (_, names) in &types {
        let mut sub_n = Vec::new();
        for (_, langs) in names {
            let mut sub_l = Vec::new();
            for _ in langs {
                sub_l.push(cur);
                cur += 16;
            }
            sub_n.push(sub_l);
        }
        data_entry_offsets.push(sub_n);
    }

    while cur % 8 != 0 {
        cur += 1;
    }
    let mut payload_offsets = Vec::new();
    let mut payloads = Vec::new();
    for (_, names) in &types {
        let mut sub_n = Vec::new();
        for (_, langs) in names {
            let mut sub_l = Vec::new();
            for (_, data) in langs {
                sub_l.push(cur);
                let start_len = payloads.len();
                payloads.extend_from_slice(data);
                while payloads.len() % 8 != 0 {
                    payloads.push(0);
                }
                cur += payloads.len() - start_len;
            }
            sub_n.push(sub_l);
        }
        payload_offsets.push(sub_n);
    }

    let write_dir_header = |buf: &mut Vec<u8>, id_entries: u16| {
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&id_entries.to_le_bytes());
    };

    write_dir_header(&mut rsrc, types.len() as u16);
    for (i, (type_id, _)) in types.iter().enumerate() {
        rsrc.extend_from_slice(&(*type_id as u32).to_le_bytes());
        rsrc.extend_from_slice(&((type_dir_offsets[i] as u32) | 0x8000_0000).to_le_bytes());
    }

    for (i, (_, names)) in types.iter().enumerate() {
        assert_eq!(rsrc.len(), type_dir_offsets[i]);
        write_dir_header(&mut rsrc, names.len() as u16);
        for (j, (name_id, _)) in names.iter().enumerate() {
            rsrc.extend_from_slice(&(*name_id as u32).to_le_bytes());
            rsrc.extend_from_slice(&((name_dir_offsets[i][j] as u32) | 0x8000_0000).to_le_bytes());
        }
    }

    for (i, (_, names)) in types.iter().enumerate() {
        for (j, (_, langs)) in names.iter().enumerate() {
            assert_eq!(rsrc.len(), name_dir_offsets[i][j]);
            write_dir_header(&mut rsrc, langs.len() as u16);
            for (k, (lang_id, _)) in langs.iter().enumerate() {
                rsrc.extend_from_slice(&(*lang_id as u32).to_le_bytes());
                rsrc.extend_from_slice(&(data_entry_offsets[i][j][k] as u32).to_le_bytes());
            }
        }
    }

    let mut reloc_positions = Vec::new();
    for (i, (_, names)) in types.iter().enumerate() {
        for (j, (_, langs)) in names.iter().enumerate() {
            for (k, (_, data)) in langs.iter().enumerate() {
                assert_eq!(rsrc.len(), data_entry_offsets[i][j][k]);
                reloc_positions.push(rsrc.len() as u32);
                rsrc.extend_from_slice(&(payload_offsets[i][j][k] as u32).to_le_bytes());
                rsrc.extend_from_slice(&(data.len() as u32).to_le_bytes());
                rsrc.extend_from_slice(&0u32.to_le_bytes());
                rsrc.extend_from_slice(&0u32.to_le_bytes());
            }
        }
    }

    while rsrc.len() % 8 != 0 {
        rsrc.push(0);
    }
    rsrc.extend_from_slice(&payloads);
    assert_eq!(rsrc.len(), cur);

    let raw_data_ptr = 20u32 + 40u32;
    let relocs_ptr = raw_data_ptr + (rsrc.len() as u32);
    let n_relocs = reloc_positions.len() as u16;
    let symtab_ptr = relocs_ptr + (reloc_positions.len() as u32) * 10;

    let mut coff = Vec::with_capacity(symtab_ptr as usize + 22);
    coff.extend_from_slice(&0x8664u16.to_le_bytes());
    coff.extend_from_slice(&1u16.to_le_bytes());
    coff.extend_from_slice(&0u32.to_le_bytes());
    coff.extend_from_slice(&symtab_ptr.to_le_bytes());
    coff.extend_from_slice(&1u32.to_le_bytes());
    coff.extend_from_slice(&0u16.to_le_bytes());
    coff.extend_from_slice(&0u16.to_le_bytes());

    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes());
    coff.extend_from_slice(&0u32.to_le_bytes());
    coff.extend_from_slice(&(rsrc.len() as u32).to_le_bytes());
    coff.extend_from_slice(&raw_data_ptr.to_le_bytes());
    coff.extend_from_slice(&relocs_ptr.to_le_bytes());
    coff.extend_from_slice(&0u32.to_le_bytes());
    coff.extend_from_slice(&n_relocs.to_le_bytes());
    coff.extend_from_slice(&0u16.to_le_bytes());
    coff.extend_from_slice(&0x4040_0040u32.to_le_bytes());

    coff.extend_from_slice(&rsrc);

    for pos in reloc_positions {
        coff.extend_from_slice(&pos.to_le_bytes());
        coff.extend_from_slice(&0u32.to_le_bytes());
        coff.extend_from_slice(&0x0003u16.to_le_bytes());
    }

    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes());
    coff.extend_from_slice(&1i16.to_le_bytes());
    coff.extend_from_slice(&0u16.to_le_bytes());
    coff.push(3u8);
    coff.push(0u8);

    coff.extend_from_slice(&4u32.to_le_bytes());

    coff
}
