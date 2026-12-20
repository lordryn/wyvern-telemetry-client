use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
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

    // Provide default empty/placeholder paths for compile-time optional embedded blobs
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

    let ico_bytes = fs::read(manifest_dir.join("windows/wyvern.ico")).expect("read wyvern.ico");

    let coff = build_win64_resource_coff(&ico_bytes);
    let obj_path = out_dir.join("wyvern_resources.o");
    fs::write(&obj_path, coff).expect("write wyvern_resources.o");
    println!("cargo:rustc-link-arg-bins={}", obj_path.display());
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

        // GRPICONDIRENTRY: first 12 bytes match ICONDIRENTRY, followed by u16 nID
        group_dir.extend_from_slice(&entry[0..12]);
        group_dir.extend_from_slice(&icon_id.to_le_bytes());

        items.push(ResourceItem {
            type_id: 3, // RT_ICON
            name_id: icon_id,
            lang_id: 0x0409,
            data: ico[image_off..image_off + bytes_in_res].to_vec(),
        });
    }

    // RT_GROUP_ICON = 14, ID = 1
    items.push(ResourceItem {
        type_id: 14,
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

fn build_version_block(key: &str, value: &[u8], value_is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // placeholder wLength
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

fn build_vs_version_info() -> Vec<u8> {
    // VS_FIXEDFILEINFO (52 bytes) for v0.2.3.0
    let mut fixed = Vec::with_capacity(52);
    fixed.extend_from_slice(&0xFEEF04BDu32.to_le_bytes()); // dwSignature
    fixed.extend_from_slice(&0x00010000u32.to_le_bytes()); // dwStrucVersion
    fixed.extend_from_slice(&((0u32 << 16) | 2u32).to_le_bytes()); // dwFileVersionMS (0.2)
    fixed.extend_from_slice(&((3u32 << 16) | 0u32).to_le_bytes()); // dwFileVersionLS (3.0)
    fixed.extend_from_slice(&((0u32 << 16) | 2u32).to_le_bytes()); // dwProductVersionMS (0.2)
    fixed.extend_from_slice(&((3u32 << 16) | 0u32).to_le_bytes()); // dwProductVersionLS (3.0)
    fixed.extend_from_slice(&0x3Fu32.to_le_bytes()); // dwFileFlagsMask
    fixed.extend_from_slice(&0u32.to_le_bytes()); // dwFileFlags
    fixed.extend_from_slice(&0x00040004u32.to_le_bytes()); // VOS_NT_WINDOWS32
    fixed.extend_from_slice(&0x00000001u32.to_le_bytes()); // VFT_APP
    fixed.extend_from_slice(&0u32.to_le_bytes()); // dwFileSubtype
    fixed.extend_from_slice(&0u32.to_le_bytes()); // dwFileDateMS
    fixed.extend_from_slice(&0u32.to_le_bytes()); // dwFileDateLS

    let strings = vec![
        build_string_entry("CompanyName", "Wyvern"),
        build_string_entry("FileDescription", "Wyvern Telemetry"),
        build_string_entry("FileVersion", "0.2.3.0"),
        build_string_entry("InternalName", "Wyvern Telemetry"),
        build_string_entry("OriginalFilename", "Wyvern Telemetry.exe"),
        build_string_entry("ProductName", "Wyvern Telemetry"),
        build_string_entry("ProductVersion", "0.2.3.0"),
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

fn build_win64_resource_coff(ico: &[u8]) -> Vec<u8> {
    let mut items = parse_ico_resources(ico);
    // RT_VERSION = 16, ID = 1
    items.push(ResourceItem {
        type_id: 16,
        name_id: 1,
        lang_id: 0x0409,
        data: build_vs_version_info(),
    });

    items.sort_by_key(|r| (r.type_id, r.name_id, r.lang_id));

    // Group by type_id -> name_id -> lang_id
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

    // Compute directory layout inside .rsrc section:
    // Root dir: 16 + 8 * types.len()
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
                cur += 16; // IMAGE_RESOURCE_DATA_ENTRY is 16 bytes
            }
            sub_n.push(sub_l);
        }
        data_entry_offsets.push(sub_n);
    }

    // Align raw payload area to 8 bytes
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
        buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
        buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
        buf.extend_from_slice(&id_entries.to_le_bytes()); // NumberOfIdEntries
    };

    // 1. Root directory
    write_dir_header(&mut rsrc, types.len() as u16);
    for (i, (type_id, _)) in types.iter().enumerate() {
        rsrc.extend_from_slice(&(*type_id as u32).to_le_bytes());
        rsrc.extend_from_slice(&((type_dir_offsets[i] as u32) | 0x8000_0000).to_le_bytes());
    }

    // 2. Type directories
    for (i, (_, names)) in types.iter().enumerate() {
        assert_eq!(rsrc.len(), type_dir_offsets[i]);
        write_dir_header(&mut rsrc, names.len() as u16);
        for (j, (name_id, _)) in names.iter().enumerate() {
            rsrc.extend_from_slice(&(*name_id as u32).to_le_bytes());
            rsrc.extend_from_slice(&((name_dir_offsets[i][j] as u32) | 0x8000_0000).to_le_bytes());
        }
    }

    // 3. Name directories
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

    // 4. Data entries + relocation offsets
    let mut reloc_positions = Vec::new();
    for (i, (_, names)) in types.iter().enumerate() {
        for (j, (_, langs)) in names.iter().enumerate() {
            for (k, (_, data)) in langs.iter().enumerate() {
                assert_eq!(rsrc.len(), data_entry_offsets[i][j][k]);
                reloc_positions.push(rsrc.len() as u32);
                rsrc.extend_from_slice(&(payload_offsets[i][j][k] as u32).to_le_bytes()); // OffsetToData (section-relative + ADDR32NB reloc)
                rsrc.extend_from_slice(&(data.len() as u32).to_le_bytes()); // Size
                rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
                rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
            }
        }
    }

    while rsrc.len() % 8 != 0 {
        rsrc.push(0);
    }
    rsrc.extend_from_slice(&payloads);
    assert_eq!(rsrc.len(), cur);

    // Build x86_64 COFF object:
    // Header (20 bytes) + 1 Section Header ".rsrc\0\0\0" (40 bytes) + rsrc data + relocs (10 bytes each) + 1 symbol (18 bytes) + string table (4 bytes)
    let raw_data_ptr = 20u32 + 40u32;
    let relocs_ptr = raw_data_ptr + (rsrc.len() as u32);
    let n_relocs = reloc_positions.len() as u16;
    let symtab_ptr = relocs_ptr + (reloc_positions.len() as u32) * 10;

    let mut coff = Vec::with_capacity(symtab_ptr as usize + 22);
    // IMAGE_FILE_HEADER
    coff.extend_from_slice(&0x8664u16.to_le_bytes()); // IMAGE_FILE_MACHINE_AMD64
    coff.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    coff.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    coff.extend_from_slice(&symtab_ptr.to_le_bytes()); // PointerToSymbolTable
    coff.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    coff.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    coff.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // IMAGE_SECTION_HEADER (.rsrc$01 so linker sorts cleanly into .rsrc)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    coff.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    coff.extend_from_slice(&(rsrc.len() as u32).to_le_bytes()); // SizeOfRawData
    coff.extend_from_slice(&raw_data_ptr.to_le_bytes()); // PointerToRawData
    coff.extend_from_slice(&relocs_ptr.to_le_bytes()); // PointerToRelocations
    coff.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    coff.extend_from_slice(&n_relocs.to_le_bytes()); // NumberOfRelocations
    coff.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    // IMAGE_SCN_CNT_INITIALIZED_DATA (0x40) | IMAGE_SCN_MEM_READ (0x40000000) | ALIGN_8BYTES (0x00400000)
    coff.extend_from_slice(&0x4040_0040u32.to_le_bytes());

    // Section raw data
    coff.extend_from_slice(&rsrc);

    // Relocations (10 bytes each: VirtualAddress u32, SymbolTableIndex u32, Type u16)
    for pos in reloc_positions {
        coff.extend_from_slice(&pos.to_le_bytes());
        coff.extend_from_slice(&0u32.to_le_bytes()); // Symbol 0 (.rsrc)
        coff.extend_from_slice(&0x0003u16.to_le_bytes()); // IMAGE_REL_AMD64_ADDR32NB
    }

    // Symbol table: Symbol 0 = ".rsrc", Value = 0, SectionNumber = 1, Type = 0, StorageClass = IMAGE_SYM_CLASS_STATIC (3), NumberOfAuxSymbols = 0
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // Value = 0 (start of .rsrc section)
    coff.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber = 1
    coff.extend_from_slice(&0u16.to_le_bytes()); // Type = 0
    coff.push(3u8); // StorageClass = STATIC
    coff.push(0u8); // NumberOfAuxSymbols = 0

    // Empty COFF string table (4-byte length = 4)
    coff.extend_from_slice(&4u32.to_le_bytes());

    coff
}
