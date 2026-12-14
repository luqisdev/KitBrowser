use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/brand/kitbw.ico");

    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let out_path = PathBuf::from(&out_dir);

    // Navigate from target/<profile>/build/kitbw-<hash>/out up to target/<profile>
    if let (Some(build_root), Some(profile_dir)) =
        (out_path.ancestors().nth(2), out_path.ancestors().nth(3))
        && let Some(loader_dll) =
            find_x64_webview2_loader(build_root).or_else(find_x64_webview2_loader_in_cargo_home)
    {
        let dest = profile_dir.join("WebView2Loader.dll");
        let _ = fs::copy(&loader_dll, &dest);
    }

    // Embed assets/brand/kitbw.ico as PE RT_ICON + RT_GROUP_ICON (ID 1) via a COFF x64 .rsrc object.
    // Works cleanly with x86_64-pc-windows-gnu without requiring external windres / rc.exe.
    let ico_path = Path::new("assets/brand/kitbw.ico");
    if ico_path.is_file() {
        match fs::read(ico_path).and_then(|bytes| build_icon_coff_x64(&bytes)) {
            Ok(obj_bytes) => {
                let obj_path = out_path.join("kitbw_icon.o");
                if fs::write(&obj_path, obj_bytes).is_ok() {
                    println!("cargo:rustc-link-arg-bin=kitbw={}", obj_path.display());
                }
            }
            Err(err) => {
                println!("cargo:warning=Failed to embed kitbw.ico: {err}");
            }
        }
    }
}

fn find_x64_webview2_loader(build_root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(build_root).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("webview2-com-sys-") {
            let candidate = entry
                .path()
                .join("out")
                .join("x64")
                .join("WebView2Loader.dll");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_x64_webview2_loader_in_cargo_home() -> Option<PathBuf> {
    let cargo_home = env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| {
        env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(|h| PathBuf::from(h).join(".cargo"))
    })?;
    let reg_src = cargo_home.join("registry").join("src");
    let indices = fs::read_dir(reg_src).ok()?;
    for idx in indices.flatten() {
        let crates = match fs::read_dir(idx.path()) {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        for crate_dir in crates.flatten() {
            let name = crate_dir.file_name();
            if name.to_string_lossy().starts_with("webview2-com-sys-") {
                let candidate = crate_dir.path().join("x64").join("WebView2Loader.dll");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn u16_le(v: u16, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32_le(v: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_dir_header(num_ids: u16, out: &mut Vec<u8>) {
    u32_le(0, out); // Characteristics
    u32_le(0, out); // TimeDateStamp
    u16_le(0, out); // MajorVersion
    u16_le(0, out); // MinorVersion
    u16_le(0, out); // NumberOfNamedEntries
    u16_le(num_ids, out); // NumberOfIdEntries
}

fn align4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn build_icon_coff_x64(ico: &[u8]) -> std::io::Result<Vec<u8>> {
    let bad = |msg: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, msg);
    if ico.len() < 6 {
        return Err(bad("ICO too short"));
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 || ico.len() < 6 + count * 16 {
        return Err(bad("Invalid ICO header"));
    }

    let mut images: Vec<Vec<u8>> = Vec::with_capacity(count);
    let mut grp_icon = Vec::with_capacity(6 + count * 14);
    u16_le(0, &mut grp_icon);
    u16_le(1, &mut grp_icon);
    u16_le(count as u16, &mut grp_icon);

    for i in 0..count {
        let off = 6 + i * 16;
        let width = ico[off];
        let height = ico[off + 1];
        let color_count = ico[off + 2];
        let planes = u16::from_le_bytes([ico[off + 4], ico[off + 5]]);
        let bit_count = u16::from_le_bytes([ico[off + 6], ico[off + 7]]);
        let bytes_in_res =
            u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]]) as usize;
        let image_offset =
            u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]])
                as usize;
        if image_offset + bytes_in_res > ico.len() {
            return Err(bad("ICO entry out of bounds"));
        }
        images.push(ico[image_offset..image_offset + bytes_in_res].to_vec());

        // GRPICONDIRENTRY (14 bytes)
        grp_icon.push(width);
        grp_icon.push(height);
        grp_icon.push(color_count);
        grp_icon.push(0);
        u16_le(planes, &mut grp_icon);
        u16_le(bit_count, &mut grp_icon);
        u32_le(bytes_in_res as u32, &mut grp_icon);
        u16_le((i + 1) as u16, &mut grp_icon); // nId matches RT_ICON id
    }

    // Build .rsrc$01 section raw bytes
    // Tree:
    //   Root dir: [RT_ICON(3) -> type_icon_dir, RT_GROUP_ICON(14) -> type_grp_dir]
    //   type_icon_dir: [1..=count -> lang_dir_icon[i]]
    //   type_grp_dir:  [1 -> lang_dir_grp]
    //   lang_dir_*:    [0x0409 (en-US) -> data_entry]
    let mut rsrc = Vec::new();
    let mut reloc_offsets: Vec<u32> = Vec::new();

    // 1. Root directory (2 entries: 3, 14)
    let root_off = 0usize;
    push_dir_header(2, &mut rsrc);
    let root_e0_off = rsrc.len();
    u32_le(3, &mut rsrc); // RT_ICON
    u32_le(0, &mut rsrc); // patch later
    let root_e1_off = rsrc.len();
    u32_le(14, &mut rsrc); // RT_GROUP_ICON
    u32_le(0, &mut rsrc); // patch later

    // 2. RT_ICON type dir
    let type_icon_off = rsrc.len();
    push_dir_header(count as u16, &mut rsrc);
    let mut type_icon_entry_offs = Vec::with_capacity(count);
    for i in 0..count {
        type_icon_entry_offs.push(rsrc.len());
        u32_le((i + 1) as u32, &mut rsrc);
        u32_le(0, &mut rsrc); // patch later
    }

    // 3. RT_GROUP_ICON type dir
    let type_grp_off = rsrc.len();
    push_dir_header(1, &mut rsrc);
    let type_grp_entry_off = rsrc.len();
    u32_le(1, &mut rsrc); // Group icon ID 1
    u32_le(0, &mut rsrc); // patch later

    // 4. Language dirs (one per RT_ICON + one for RT_GROUP_ICON)
    let mut lang_icon_entry_offs = Vec::with_capacity(count);
    for &entry_off in type_icon_entry_offs.iter().take(count) {
        let l_off = rsrc.len();
        patch_u32(&mut rsrc, entry_off + 4, 0x8000_0000 | (l_off as u32));
        push_dir_header(1, &mut rsrc);
        lang_icon_entry_offs.push(rsrc.len());
        u32_le(0x0409, &mut rsrc);
        u32_le(0, &mut rsrc); // patch later
    }
    let lang_grp_off = rsrc.len();
    patch_u32(
        &mut rsrc,
        type_grp_entry_off + 4,
        0x8000_0000 | (lang_grp_off as u32),
    );
    push_dir_header(1, &mut rsrc);
    let lang_grp_entry_off = rsrc.len();
    u32_le(0x0409, &mut rsrc);
    u32_le(0, &mut rsrc); // patch later

    // Patch root entries
    patch_u32(
        &mut rsrc,
        root_off + root_e0_off + 4,
        0x8000_0000 | (type_icon_off as u32),
    );
    patch_u32(
        &mut rsrc,
        root_off + root_e1_off + 4,
        0x8000_0000 | (type_grp_off as u32),
    );

    // 5. IMAGE_RESOURCE_DATA_ENTRY slots
    let mut data_entry_icon_offs = Vec::with_capacity(count);
    for i in 0..count {
        let de_off = rsrc.len();
        patch_u32(&mut rsrc, lang_icon_entry_offs[i] + 4, de_off as u32);
        data_entry_icon_offs.push(de_off);
        reloc_offsets.push(de_off as u32);
        u32_le(0, &mut rsrc); // OffsetToData (patched + ADDR32NB reloc)
        u32_le(images[i].len() as u32, &mut rsrc);
        u32_le(0, &mut rsrc); // CodePage
        u32_le(0, &mut rsrc); // Reserved
    }
    let data_entry_grp_off = rsrc.len();
    patch_u32(&mut rsrc, lang_grp_entry_off + 4, data_entry_grp_off as u32);
    reloc_offsets.push(data_entry_grp_off as u32);
    u32_le(0, &mut rsrc); // OffsetToData (patched + ADDR32NB reloc)
    u32_le(grp_icon.len() as u32, &mut rsrc);
    u32_le(0, &mut rsrc);
    u32_le(0, &mut rsrc);

    // 6. Resource payloads (4-byte aligned)
    for (i, img) in images.iter().enumerate() {
        align4(&mut rsrc);
        let payload_off = rsrc.len() as u32;
        patch_u32(&mut rsrc, data_entry_icon_offs[i], payload_off);
        rsrc.extend_from_slice(img);
    }
    align4(&mut rsrc);
    let grp_payload_off = rsrc.len() as u32;
    patch_u32(&mut rsrc, data_entry_grp_off, grp_payload_off);
    rsrc.extend_from_slice(&grp_icon);
    align4(&mut rsrc);

    // Build minimal COFF x64 object file:
    //   COFF header (20 bytes)
    //   Section header ".rsrc$01" (40 bytes)
    //   Section raw data (rsrc)
    //   Relocations (reloc_offsets.len() * 10 bytes)
    //   Symbol table (1 symbol: ".rsrc$01", 18 bytes)
    //   String table (4 bytes: size=4)
    let raw_data_ptr = 20u32 + 40u32;
    let reloc_ptr = raw_data_ptr + rsrc.len() as u32;
    let num_relocs = reloc_offsets.len() as u16;
    let sym_ptr = reloc_ptr + (reloc_offsets.len() as u32) * 10;

    let mut obj = Vec::with_capacity(sym_ptr as usize + 22);
    // IMAGE_FILE_HEADER
    u16_le(0x8664, &mut obj); // Machine: AMD64
    u16_le(1, &mut obj); // NumberOfSections
    u32_le(0, &mut obj); // TimeDateStamp
    u32_le(sym_ptr, &mut obj); // PointerToSymbolTable
    u32_le(1, &mut obj); // NumberOfSymbols
    u16_le(0, &mut obj); // SizeOfOptionalHeader
    u16_le(0, &mut obj); // Characteristics

    // IMAGE_SECTION_HEADER ".rsrc$01"
    obj.extend_from_slice(b".rsrc$01");
    u32_le(0, &mut obj); // VirtualSize
    u32_le(0, &mut obj); // VirtualAddress
    u32_le(rsrc.len() as u32, &mut obj); // SizeOfRawData
    u32_le(raw_data_ptr, &mut obj); // PointerToRawData
    u32_le(reloc_ptr, &mut obj); // PointerToRelocations
    u32_le(0, &mut obj); // PointerToLinenumbers
    u16_le(num_relocs, &mut obj); // NumberOfRelocations
    u16_le(0, &mut obj); // NumberOfLinenumbers
    // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | IMAGE_SCN_ALIGN_4BYTES
    u32_le(0x4030_0040, &mut obj);

    // Raw data
    obj.extend_from_slice(&rsrc);

    // Relocations: IMAGE_REL_AMD64_ADDR32NB (3) referencing symbol 0 (".rsrc$01")
    for roff in reloc_offsets {
        u32_le(roff, &mut obj); // VirtualAddress
        u32_le(0, &mut obj); // SymbolTableIndex
        u16_le(3, &mut obj); // Type: IMAGE_REL_AMD64_ADDR32NB
    }

    // Symbol table: 1 symbol ".rsrc$01"
    obj.extend_from_slice(b".rsrc$01");
    u32_le(0, &mut obj); // Value
    u16_le(1, &mut obj); // SectionNumber (1-based)
    u16_le(0, &mut obj); // Type
    obj.push(3); // StorageClass: IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty string table (length = 4)
    u32_le(4, &mut obj);

    Ok(obj)
}

fn patch_u32(buf: &mut [u8], off: usize, val: u32) {
    buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
}
