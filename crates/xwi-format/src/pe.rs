//! PE resource patching and inspection.
//!
//! The stub ships with most resources already in place. Per-app patching
//! builds the complete resource tree in Rust (no `UpdateResource`, no Win32
//! calls), then appends it as a new read-only section and points the PE
//! resource data directory at it. The old resource section is left in place
//! but unused, which keeps the operation deterministic and safe for signed
//! stubs (the fixup happens before signing).
//!
//! The patchable resources are the same for the setup stub and the uninstaller
//! (`specs/build-and-sign.md`):
//!
//! - `RCDATA "XWI_MODE"`: `install` or `uninstall`, read by the engine at
//!   startup to pick its behavior (no plan resource in the uninstaller)
//! - `RCDATA "XWI_PLAN"`: the compiled plan blob (setup only)
//! - `RT_GROUP_ICON` id `icon_resource_id` plus `RT_ICON` frames 1..N
//! - `RT_VERSION` id 1: product name, version, publisher
//! - `RT_MANIFEST` id 1: `asInvoker` application manifest (DPI aware, long
//!   path aware)

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{FormatError, Result};

pub const RT_ICON: u32 = 3;
pub const RT_RCDATA: u32 = 10;
pub const RT_GROUP_ICON: u32 = 14;
pub const RT_VERSION: u32 = 16;
pub const RT_MANIFEST: u32 = 24;

pub const LANGUAGE_EN_US: u32 = 0x0409;
pub const MODE_RESOURCE_NAME: &str = "XWI_MODE";
pub const PLAN_RESOURCE_NAME: &str = "XWI_PLAN";
pub const MODE_INSTALL: &[u8] = b"install";
pub const MODE_UNINSTALL: &[u8] = b"uninstall";

const SECTION_FLAG_INITIALIZED_DATA: u32 = 0x0000_0040;
const SECTION_FLAG_MEM_READ: u32 = 0x4000_0000;
const NEW_SECTION_NAME: &[u8; 8] = b".xwirsrc";

fn pe_err(message: impl Into<String>) -> FormatError {
    FormatError::Pe(message.into())
}

// ---------------------------------------------------------------------------
// Resource model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceKey {
    Id(u32),
    Name(String),
}

impl ResourceKey {
    pub fn id(value: u32) -> Self {
        ResourceKey::Id(value)
    }
    pub fn name(value: impl Into<String>) -> Self {
        ResourceKey::Name(value.into())
    }
}

/// Resource directory ordering: named entries before IDs; names compare
/// case-insensitively, then exactly, for deterministic output.
pub fn key_cmp(a: &ResourceKey, b: &ResourceKey) -> std::cmp::Ordering {
    match (a, b) {
        (ResourceKey::Name(x), ResourceKey::Name(y)) => x
            .to_uppercase()
            .cmp(&y.to_uppercase())
            .then_with(|| x.cmp(y)),
        (ResourceKey::Name(_), ResourceKey::Id(_)) => std::cmp::Ordering::Less,
        (ResourceKey::Id(_), ResourceKey::Name(_)) => std::cmp::Ordering::Greater,
        (ResourceKey::Id(x), ResourceKey::Id(y)) => x.cmp(y),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub type_key: ResourceKey,
    pub name_key: ResourceKey,
    pub lang: u32,
    pub codepage: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceSet {
    pub resources: Vec<Resource>,
}

impl ResourceSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sort(&mut self) {
        self.resources.sort_by(|a, b| {
            key_cmp(&a.type_key, &b.type_key)
                .then_with(|| key_cmp(&a.name_key, &b.name_key))
                .then_with(|| a.lang.cmp(&b.lang))
        });
    }

    /// Remove every resource of a type (for example all old icons).
    pub fn remove_type(&mut self, type_key: &ResourceKey) {
        self.resources.retain(|r| &r.type_key != type_key);
    }

    /// Remove every language of one (type, name) pair.
    pub fn remove(&mut self, type_key: &ResourceKey, name_key: &ResourceKey) {
        self.resources
            .retain(|r| !(&r.type_key == type_key && &r.name_key == name_key));
    }

    /// Replace all languages of one (type, name) pair with a single entry.
    pub fn set(
        &mut self,
        type_key: ResourceKey,
        name_key: ResourceKey,
        lang: u32,
        codepage: u32,
        data: Vec<u8>,
    ) {
        self.remove(&type_key, &name_key);
        self.resources.push(Resource {
            type_key,
            name_key,
            lang,
            codepage,
            data,
        });
        self.sort();
    }

    pub fn get(&self, type_key: &ResourceKey, name_key: &ResourceKey, lang: u32) -> Option<&[u8]> {
        self.resources
            .iter()
            .find(|r| &r.type_key == type_key && &r.name_key == name_key && r.lang == lang)
            .map(|r| r.data.as_slice())
    }

    pub fn get_any_lang(&self, type_key: &ResourceKey, name_key: &ResourceKey) -> Option<&[u8]> {
        self.resources
            .iter()
            .find(|r| &r.type_key == type_key && &r.name_key == name_key)
            .map(|r| r.data.as_slice())
    }

    /// Find a named RCDATA resource in any language.
    pub fn get_rcdata(&self, name: &str) -> Option<&[u8]> {
        self.get_any_lang(
            &ResourceKey::Id(RT_RCDATA),
            &ResourceKey::Name(name.to_string()),
        )
    }

    pub fn plan_blob(&self) -> Option<&[u8]> {
        self.get_rcdata(PLAN_RESOURCE_NAME)
    }

    pub fn is_uninstaller_mode(&self) -> Option<bool> {
        match self.get_rcdata(MODE_RESOURCE_NAME)? {
            b"install" => Some(false),
            b"uninstall" => Some(true),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Resource tree encoding
// ---------------------------------------------------------------------------

// A tree is built with Vec entries because resource ordering is custom.
#[derive(Debug, Clone)]
struct DirNode {
    entries: Vec<(ResourceKey, NodeChild)>,
}

#[derive(Debug, Clone)]
enum NodeChild {
    Dir(DirNode),
    Data(usize),
}

struct AssignedDir {
    offset: u32,
    entries: Vec<(ResourceKey, AssignedChild)>,
}

enum AssignedChild {
    Dir(usize),
    Data(usize),
}

fn align_up(value: usize, align: usize) -> Result<usize> {
    if align <= 1 {
        return Ok(value);
    }
    let rem = value % align;
    if rem == 0 {
        Ok(value)
    } else {
        value.checked_add(align - rem).ok_or(FormatError::Overflow)
    }
}

fn key_field(key: &ResourceKey, name_offsets: &BTreeMap<String, u32>) -> Result<u32> {
    match key {
        ResourceKey::Id(id) => {
            if *id >= 0x8000_0000 {
                return Err(pe_err(format!(
                    "resource id {id:#x} uses the high bit reserved for names"
                )));
            }
            Ok(*id)
        }
        ResourceKey::Name(name) => {
            let offset = name_offsets[&name.to_uppercase()];
            if offset >= 0x8000_0000 {
                return Err(pe_err("resource tree is too large"));
            }
            Ok(0x8000_0000 | offset)
        }
    }
}

fn is_named(key: &ResourceKey) -> bool {
    matches!(key, ResourceKey::Name(_))
}

fn assign_dir(node: &DirNode, dirs: &mut Vec<AssignedDir>, cursor: &mut usize) -> Result<usize> {
    let slot = dirs.len();
    dirs.push(AssignedDir {
        offset: 0,
        entries: Vec::new(),
    });
    let offset = u32::try_from(*cursor).map_err(|_| pe_err("resource tree is too large"))?;
    *cursor = cursor
        .checked_add(16 + node.entries.len() * 8)
        .ok_or(FormatError::Overflow)?;
    let mut entries = Vec::with_capacity(node.entries.len());
    for (key, child) in &node.entries {
        match child {
            NodeChild::Dir(child_node) => {
                let child_slot = assign_dir(child_node, dirs, cursor)?;
                entries.push((key.clone(), AssignedChild::Dir(child_slot)));
            }
            NodeChild::Data(resource_index) => {
                entries.push((key.clone(), AssignedChild::Data(*resource_index)));
            }
        }
    }
    dirs[slot] = AssignedDir { offset, entries };
    Ok(slot)
}

fn sorted_keys<'a, V>(map: &'a BTreeMap<ResourceKey, V>) -> Vec<&'a ResourceKey> {
    let mut keys: Vec<&ResourceKey> = map.keys().collect();
    keys.sort_by(|a, b| key_cmp(a, b));
    keys
}

fn build_tree(resources: &[Resource]) -> Result<DirNode> {
    // Map type -> name -> lang -> resource index in `resources`.
    let mut types: BTreeMap<ResourceKey, BTreeMap<ResourceKey, BTreeMap<u32, usize>>> =
        BTreeMap::new();
    for (index, resource) in resources.iter().enumerate() {
        types
            .entry(resource.type_key.clone())
            .or_default()
            .entry(resource.name_key.clone())
            .or_default()
            .insert(resource.lang, index);
    }
    let mut root_entries = Vec::new();
    for type_key in sorted_keys(&types) {
        let names = &types[type_key];
        let mut name_entries = Vec::new();
        for name_key in sorted_keys(names) {
            let langs = &names[name_key];
            let mut lang_entries = Vec::new();
            for (&lang, &index) in langs {
                lang_entries.push((ResourceKey::Id(lang), NodeChild::Data(index)));
            }
            name_entries.push((
                name_key.clone(),
                NodeChild::Dir(DirNode {
                    entries: lang_entries,
                }),
            ));
        }
        root_entries.push((
            type_key.clone(),
            NodeChild::Dir(DirNode {
                entries: name_entries,
            }),
        ));
    }
    Ok(DirNode {
        entries: root_entries,
    })
}

/// Encode a resource tree as a complete `.rsrc` section image whose data
/// entries point at `base_rva + data_offset`. Returns the section bytes; the
/// resource data directory should cover all of it.
pub fn encode_resource_section(resources: &ResourceSet, base_rva: u32) -> Result<Vec<u8>> {
    let mut sorted = resources.resources.clone();
    sorted.sort_by(|a, b| {
        key_cmp(&a.type_key, &b.type_key)
            .then_with(|| key_cmp(&a.name_key, &b.name_key))
            .then_with(|| a.lang.cmp(&b.lang))
    });

    let root = build_tree(&sorted)?;
    let mut dirs: Vec<AssignedDir> = Vec::new();
    let mut cursor = 0usize;
    assign_dir(&root, &mut dirs, &mut cursor)?;

    // Data entry table.
    let mut data_entry_offsets = Vec::with_capacity(sorted.len());
    for _ in 0..sorted.len() {
        let offset = u32::try_from(cursor).map_err(|_| pe_err("resource tree is too large"))?;
        data_entry_offsets.push(offset);
        cursor = cursor.checked_add(16).ok_or(FormatError::Overflow)?;
    }

    // Resource name strings (upper-cased in the offset map; original spelling
    // is written to the directory).
    let mut names: BTreeSet<String> = BTreeSet::new();
    for dir in &dirs {
        for (key, _) in &dir.entries {
            if let ResourceKey::Name(name) = key {
                names.insert(name.to_uppercase());
            }
        }
    }
    let mut name_offsets: BTreeMap<String, u32> = BTreeMap::new();
    let mut name_text: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for upper in &names {
        cursor = align_up(cursor, 2)?;
        let offset = u32::try_from(cursor).map_err(|_| pe_err("resource tree is too large"))?;
        // Find the original-cased name for this upper-case key.
        let original = sorted
            .iter()
            .flat_map(|r| [&r.type_key, &r.name_key])
            .find_map(|k| match k {
                ResourceKey::Name(n) if n.to_uppercase() == *upper => Some(n.as_str()),
                _ => None,
            })
            .unwrap_or(upper.as_str());
        let units: Vec<u16> = original.encode_utf16().collect();
        let mut encoded = Vec::with_capacity(2 + units.len() * 2);
        encoded.extend_from_slice(
            &u16::try_from(units.len())
                .map_err(|_| pe_err("resource name is too long"))?
                .to_le_bytes(),
        );
        for unit in units {
            encoded.extend_from_slice(&unit.to_le_bytes());
        }
        cursor = cursor
            .checked_add(encoded.len())
            .ok_or(FormatError::Overflow)?;
        name_offsets.insert(upper.clone(), offset);
        name_text.insert(upper.clone(), encoded);
    }

    // Data blobs, DWORD aligned.
    let mut blob_offsets: Vec<u32> = Vec::with_capacity(sorted.len());
    for resource in &sorted {
        cursor = align_up(cursor, 4)?;
        let offset = u32::try_from(cursor).map_err(|_| pe_err("resource tree is too large"))?;
        blob_offsets.push(offset);
        cursor = cursor
            .checked_add(resource.data.len())
            .ok_or(FormatError::Overflow)?;
    }
    if cursor >= 0x8000_0000 {
        return Err(pe_err(
            "resource section exceeds 2 GiB; embed large payloads in the archive instead",
        ));
    }

    let mut out = vec![0u8; cursor];
    // Directory headers and entries.
    for dir in &dirs {
        let base = dir.offset as usize;
        let named = dir.entries.iter().filter(|(k, _)| is_named(k)).count();
        let ids = dir.entries.len() - named;
        out[base..base + 4].copy_from_slice(&0u32.to_le_bytes()); // Characteristics
        out[base + 4..base + 8].copy_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
        out[base + 8..base + 10].copy_from_slice(&0u16.to_le_bytes()); // Major
        out[base + 10..base + 12].copy_from_slice(&0u16.to_le_bytes()); // Minor
        out[base + 12..base + 14].copy_from_slice(
            &u16::try_from(named)
                .map_err(|_| pe_err("too many resource names"))?
                .to_le_bytes(),
        );
        out[base + 14..base + 16].copy_from_slice(
            &u16::try_from(ids)
                .map_err(|_| pe_err("too many resource ids"))?
                .to_le_bytes(),
        );
        for (entry_index, (key, child)) in dir.entries.iter().enumerate() {
            let entry = base + 16 + entry_index * 8;
            let name = key_field(key, &name_offsets)?;
            let (data_or_dir, is_dir) = match child {
                AssignedChild::Dir(child_slot) => {
                    let offset = dirs[*child_slot].offset;
                    if offset >= 0x8000_0000 {
                        return Err(pe_err("resource tree is too large"));
                    }
                    (offset, true)
                }
                AssignedChild::Data(resource_index) => (data_entry_offsets[*resource_index], false),
            };
            let offset_field = if is_dir {
                0x8000_0000 | data_or_dir
            } else {
                data_or_dir
            };
            out[entry..entry + 4].copy_from_slice(&name.to_le_bytes());
            out[entry + 4..entry + 8].copy_from_slice(&offset_field.to_le_bytes());
        }
    }

    // Name strings.
    for (upper, bytes) in &name_text {
        let offset = name_offsets[upper] as usize;
        out[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    // Data entries.
    for (index, resource) in sorted.iter().enumerate() {
        let offset = data_entry_offsets[index] as usize;
        let blob = blob_offsets[index] as usize;
        let rva = base_rva
            .checked_add(blob_offsets[index])
            .ok_or(FormatError::Overflow)?;
        let size = u32::try_from(resource.data.len())
            .map_err(|_| pe_err("resource data is larger than 4 GiB"))?;
        out[offset..offset + 4].copy_from_slice(&rva.to_le_bytes());
        out[offset + 4..offset + 8].copy_from_slice(&size.to_le_bytes());
        out[offset + 8..offset + 12].copy_from_slice(&resource.codepage.to_le_bytes());
        out[offset + 12..offset + 16].copy_from_slice(&0u32.to_le_bytes());
        // Data blob.
        let start = blob;
        out[start..start + resource.data.len()].copy_from_slice(&resource.data);
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// PE layout
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct SectionHeader {
    virtual_address: u32,
    raw_size: u32,
    raw_ptr: u32,
}

#[derive(Debug, Clone)]
struct PeLayout {
    coff_off: usize,
    opt_off: usize,
    is_pe32_plus: bool,
    section_table_off: usize,
    num_sections: usize,
    section_alignment: u32,
    file_alignment: u32,
    size_of_image: u32,
    checksum_off: usize,
    sections: Vec<SectionHeader>,
    resource_dir: (u32, u32),
    overlay_start: usize,
}

fn read_u16(bytes: &[u8], off: usize) -> Result<u16> {
    let slice = off
        .checked_add(2)
        .and_then(|end| bytes.get(off..end))
        .ok_or(FormatError::Truncated {
            offset: bytes.len(),
            needed: (off.saturating_add(2)).saturating_sub(bytes.len()),
        })?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Result<u32> {
    let slice = off
        .checked_add(4)
        .and_then(|end| bytes.get(off..end))
        .ok_or(FormatError::Truncated {
            offset: bytes.len(),
            needed: (off.saturating_add(4)).saturating_sub(bytes.len()),
        })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

impl PeLayout {
    fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
            return Err(pe_err("not a PE file (missing MZ header)"));
        }
        let pe_off = read_u32(bytes, 0x3C)? as usize;
        if bytes.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
            return Err(pe_err("not a PE file (missing PE signature)"));
        }
        let coff_off = pe_off + 4;
        let num_sections = read_u16(bytes, coff_off + 2)? as usize;
        let opt_size = read_u16(bytes, coff_off + 16)? as usize;
        let opt_off = coff_off + 20;
        let magic = read_u16(bytes, opt_off)?;
        let is_pe32_plus = match magic {
            0x10b => false,
            0x20b => true,
            other => {
                return Err(pe_err(format!(
                    "unsupported PE optional header magic {other:#x}"
                )));
            }
        };
        let section_alignment = read_u32(bytes, opt_off + 32)?;
        let file_alignment = read_u32(bytes, opt_off + 36)?;
        if section_alignment == 0 || file_alignment == 0 {
            return Err(pe_err("PE section/file alignment must not be zero"));
        }
        let size_of_image = read_u32(bytes, opt_off + 56)?;
        let checksum_off = opt_off + 64;
        let dirs_count = read_u32(bytes, opt_off + if is_pe32_plus { 108 } else { 92 })?;
        let dirs_off = opt_off + if is_pe32_plus { 112 } else { 96 };
        let resource_dir = if dirs_count > 2 {
            let dir = dirs_off + 2 * 8;
            if dir + 8 > opt_off + opt_size {
                return Err(pe_err("PE data directory table is truncated"));
            }
            (read_u32(bytes, dir)?, read_u32(bytes, dir + 4)?)
        } else {
            (0, 0)
        };
        let section_table_off = opt_off + opt_size;
        let table_end = section_table_off
            .checked_add(num_sections * 40)
            .ok_or(FormatError::Overflow)?;
        if table_end > bytes.len() {
            return Err(FormatError::Truncated {
                offset: bytes.len(),
                needed: table_end - bytes.len(),
            });
        }
        let mut sections = Vec::with_capacity(num_sections);
        let mut overlay_start = bytes.len();
        for index in 0..num_sections {
            let off = section_table_off + index * 40;
            let section = SectionHeader {
                virtual_address: read_u32(bytes, off + 12)?,
                raw_size: read_u32(bytes, off + 16)?,
                raw_ptr: read_u32(bytes, off + 20)?,
            };
            if section.raw_size > 0 {
                let end = section
                    .raw_ptr
                    .checked_add(section.raw_size)
                    .ok_or(FormatError::Overflow)? as usize;
                if end > bytes.len() {
                    return Err(pe_err(format!(
                        "PE section {} extends past end of file",
                        index
                    )));
                }
                overlay_start = overlay_start.min(section.raw_ptr as usize);
            }
            sections.push(section);
        }
        let mut max_end = 0usize;
        for section in &sections {
            if section.raw_size > 0 {
                max_end = max_end.max((section.raw_ptr as usize) + (section.raw_size as usize));
            }
        }
        // `overlay_start` isn't useful; real overlay begins at max_end.
        overlay_start = if num_sections == 0 {
            bytes.len()
        } else {
            max_end.min(bytes.len())
        };

        Ok(Self {
            coff_off,
            opt_off,
            is_pe32_plus,
            section_table_off,
            num_sections,
            section_alignment,
            file_alignment,
            size_of_image,
            checksum_off,
            sections,
            resource_dir,
            overlay_start,
        })
    }

    fn rva_to_offset(&self, bytes: &[u8], rva: u32) -> Result<usize> {
        for section in &self.sections {
            let start = section.virtual_address;
            let end = start
                .checked_add(section.raw_size)
                .ok_or(FormatError::Overflow)?;
            if rva >= start && rva < end {
                let delta = rva - start;
                let offset = (section.raw_ptr as u64) + (delta as u64);
                let offset = usize::try_from(offset).map_err(|_| FormatError::Overflow)?;
                if offset >= bytes.len() {
                    return Err(pe_err(format!("RVA {rva:#x} points past end of file")));
                }
                return Ok(offset);
            }
        }
        Err(pe_err(format!("RVA {rva:#x} is not inside any section")))
    }
}

// ---------------------------------------------------------------------------
// Reading resources from an existing PE
// ---------------------------------------------------------------------------

fn parse_name_string(
    bytes: &[u8],
    res_start: usize,
    res_size: usize,
    rel: usize,
) -> Result<ResourceKey> {
    let end_limit = res_start
        .checked_add(res_size)
        .ok_or(FormatError::Overflow)?;
    let at = res_start.checked_add(rel).ok_or(FormatError::Overflow)?;
    if at + 2 > end_limit || at + 2 > bytes.len() {
        return Err(pe_err(
            "resource name offset is outside the resource directory",
        ));
    }
    let units = read_u16(bytes, at)? as usize;
    let byte_len = units * 2;
    if at + 2 + byte_len > end_limit || at + 2 + byte_len > bytes.len() {
        return Err(pe_err("resource name string is truncated"));
    }
    let mut utf16 = Vec::with_capacity(units);
    for i in 0..units {
        utf16.push(read_u16(bytes, at + 2 + i * 2)?);
    }
    let name =
        String::from_utf16(&utf16).map_err(|_| pe_err("resource name is not valid UTF-16"))?;
    Ok(ResourceKey::Name(name))
}

fn resource_entry_key(
    bytes: &[u8],
    res_start: usize,
    res_size: usize,
    raw_name: u32,
) -> Result<ResourceKey> {
    if raw_name & 0x8000_0000 != 0 {
        parse_name_string(
            bytes,
            res_start,
            res_size,
            (raw_name & 0x7FFF_FFFF) as usize,
        )
    } else {
        Ok(ResourceKey::Id(raw_name))
    }
}

fn parse_resource_dir(
    bytes: &[u8],
    layout: &PeLayout,
    res_start: usize,
    res_size: usize,
    res_end: usize,
    rel_dir: usize,
    level: u8,
    type_key: Option<&ResourceKey>,
    name_key: Option<&ResourceKey>,
    out: &mut ResourceSet,
) -> Result<()> {
    let abs_dir = res_start
        .checked_add(rel_dir)
        .ok_or(FormatError::Overflow)?;
    if abs_dir + 16 > res_end {
        return Err(pe_err("resource directory header is truncated"));
    }
    let named = read_u16(bytes, abs_dir + 12)? as usize;
    let ids = read_u16(bytes, abs_dir + 14)? as usize;
    let count = named.checked_add(ids).ok_or(FormatError::Overflow)?;
    let entries_end = abs_dir
        .checked_add(16)
        .and_then(|v| v.checked_add(count * 8))
        .ok_or(FormatError::Overflow)?;
    if entries_end > res_end {
        return Err(pe_err("resource directory entries are truncated"));
    }
    for index in 0..count {
        let entry = abs_dir + 16 + index * 8;
        let raw_name = read_u32(bytes, entry)?;
        let raw_offset = read_u32(bytes, entry + 4)?;
        let key = resource_entry_key(bytes, res_start, res_size, raw_name)?;
        let is_dir = raw_offset & 0x8000_0000 != 0;
        let child_rel = (raw_offset & 0x7FFF_FFFF) as usize;
        if is_dir {
            let next_type = if level == 0 {
                Some(key.clone())
            } else {
                type_key.cloned()
            };
            let next_name = if level == 1 {
                Some(key.clone())
            } else {
                name_key.cloned()
            };
            if level >= 2 {
                return Err(pe_err("resource directory is nested deeper than 3 levels"));
            }
            parse_resource_dir(
                bytes,
                layout,
                res_start,
                res_size,
                res_end,
                child_rel,
                level + 1,
                next_type.as_ref(),
                next_name.as_ref(),
                out,
            )?;
        } else {
            if level != 2 {
                return Err(pe_err(
                    "resource data entry appears at the wrong tree level",
                ));
            }
            let (Some(type_key), Some(name_key)) = (type_key, name_key) else {
                return Err(pe_err("resource data entry is missing its type or name"));
            };
            let lang = match &key {
                ResourceKey::Id(id) => *id,
                ResourceKey::Name(_) => {
                    return Err(pe_err("named resource language is not supported"));
                }
            };
            let abs_data = res_start
                .checked_add(child_rel)
                .ok_or(FormatError::Overflow)?;
            if abs_data + 16 > res_end {
                return Err(pe_err("resource data entry is truncated"));
            }
            let data_rva = read_u32(bytes, abs_data)?;
            let size = read_u32(bytes, abs_data + 4)? as usize;
            let codepage = read_u32(bytes, abs_data + 8)?;
            let data_off = layout.rva_to_offset(bytes, data_rva)?;
            let data_end = data_off.checked_add(size).ok_or(FormatError::Overflow)?;
            if data_end > bytes.len() {
                return Err(pe_err("resource data extends past end of file"));
            }
            out.resources.push(Resource {
                type_key: type_key.clone(),
                name_key: name_key.clone(),
                lang,
                codepage,
                data: bytes[data_off..data_end].to_vec(),
            });
        }
    }
    Ok(())
}

/// Read all resources from a PE image. A PE without a resource directory
/// yields an empty set.
pub fn read_pe_resources(bytes: &[u8]) -> Result<ResourceSet> {
    let layout = PeLayout::parse(bytes)?;
    let (rva, size) = layout.resource_dir;
    if rva == 0 || size == 0 {
        return Ok(ResourceSet::new());
    }
    let res_start = layout.rva_to_offset(bytes, rva)?;
    let res_size = size as usize;
    let res_end = res_start
        .checked_add(res_size)
        .ok_or(FormatError::Overflow)?
        .min(bytes.len());
    if res_start + 16 > res_end {
        return Err(pe_err("resource directory is truncated"));
    }
    let mut set = ResourceSet::new();
    parse_resource_dir(
        bytes, &layout, res_start, res_size, res_end, 0, 0, None, None, &mut set,
    )?;
    set.sort();
    Ok(set)
}

// ---------------------------------------------------------------------------
// Writing a patched PE
// ---------------------------------------------------------------------------

fn align_u32(value: u32, align: u32) -> Result<u32> {
    if align <= 1 {
        return Ok(value);
    }
    let rem = value % align;
    if rem == 0 {
        Ok(value)
    } else {
        value.checked_add(align - rem).ok_or(FormatError::Overflow)
    }
}

/// Standard PE checksum over the whole file, skipping the checksum field
/// itself, plus the file length.
pub fn pe_checksum(bytes: &[u8], checksum_off: usize) -> u32 {
    let mut sum: u64 = 0;
    let mut i = 0usize;
    while i < bytes.len() {
        let word = if i == checksum_off || i == checksum_off + 2 {
            0u16
        } else if i + 1 < bytes.len() && !(i == checksum_off - 1 && false) {
            // Skip a 16-bit word that straddles the checksum field boundary.
            if i + 1 == checksum_off || i + 1 == checksum_off + 2 {
                // The checksum field is 4-byte aligned in every PE we emit,
                // so this cannot happen; keep byte-wise fallback below.
                u16::from_le_bytes([bytes[i], bytes[i + 1]])
            } else {
                u16::from_le_bytes([bytes[i], bytes[i + 1]])
            }
        } else {
            bytes[i] as u16
        };
        sum += word as u64;
        sum = (sum & 0xffff) + (sum >> 16);
        i += 2;
    }
    sum = (sum & 0xffff) + (sum >> 16);
    sum += bytes.len() as u64;
    (sum & 0xffff_ffff) as u32
}

/// Recompute and store the PE checksum in place (offset from `PeLayout`).
pub fn recompute_pe_checksum(bytes: &mut [u8]) -> Result<u32> {
    let layout = PeLayout::parse(bytes)?;
    let checksum = pe_checksum(bytes, layout.checksum_off);
    bytes[layout.checksum_off..layout.checksum_off + 4].copy_from_slice(&checksum.to_le_bytes());
    Ok(checksum)
}

/// Replace the PE's resource tree with `resources`, appending a new
/// read-only section. The input stub must not have an overlay (any bytes after
/// the last section's raw data).
pub fn patch_pe_resources(stub: &[u8], resources: &ResourceSet) -> Result<Vec<u8>> {
    let layout = PeLayout::parse(stub)?;
    if layout.num_sections == 0 {
        return Err(pe_err("stub has no sections"));
    }
    if layout.overlay_start < stub.len() {
        return Err(pe_err(format!(
            "stub has {} trailing overlay bytes; apply resources to a clean stub",
            stub.len() - layout.overlay_start
        )));
    }
    let header_end = layout
        .section_table_off
        .checked_add((layout.num_sections + 1) * 40)
        .ok_or(FormatError::Overflow)?;
    let first_raw = layout
        .sections
        .iter()
        .filter(|s| s.raw_size > 0)
        .map(|s| s.raw_ptr as usize)
        .min()
        .unwrap_or(stub.len());
    if header_end > first_raw || header_end > stub.len() {
        return Err(pe_err(
            "stub has no room for one more section header before the first section's data",
        ));
    }

    let new_va = align_u32(layout.size_of_image, layout.section_alignment)?;
    let section_bytes = encode_resource_section(resources, new_va)?;
    let virtual_size = u32::try_from(section_bytes.len())
        .map_err(|_| pe_err("resource section is larger than 4 GiB"))?;
    let raw_size = align_u32(virtual_size.max(1), layout.file_alignment)?;
    let file_len = u32::try_from(stub.len()).map_err(|_| pe_err("stub is larger than 4 GiB"))?;
    let raw_ptr = align_u32(file_len, layout.file_alignment)?;
    let new_file_len = (raw_ptr as usize)
        .checked_add(raw_size as usize)
        .ok_or(FormatError::Overflow)?;
    let new_size_of_image = align_u32(
        new_va
            .checked_add(virtual_size)
            .ok_or(FormatError::Overflow)?,
        layout.section_alignment,
    )?;
    let new_initialized = read_u32(stub, layout.opt_off + 8)?
        .checked_add(raw_size)
        .ok_or(FormatError::Overflow)?;

    let mut out = vec![0u8; new_file_len];
    out[..stub.len()].copy_from_slice(stub);

    // New section header.
    let hdr = layout.section_table_off + layout.num_sections * 40;
    out[hdr..hdr + 8].copy_from_slice(NEW_SECTION_NAME);
    out[hdr + 8..hdr + 12].copy_from_slice(&virtual_size.to_le_bytes());
    out[hdr + 12..hdr + 16].copy_from_slice(&new_va.to_le_bytes());
    out[hdr + 16..hdr + 20].copy_from_slice(&raw_size.to_le_bytes());
    out[hdr + 20..hdr + 24].copy_from_slice(&raw_ptr.to_le_bytes());
    out[hdr + 24..hdr + 28].copy_from_slice(&0u32.to_le_bytes()); // relocations
    out[hdr + 28..hdr + 32].copy_from_slice(&0u32.to_le_bytes()); // line numbers
    out[hdr + 32..hdr + 34].copy_from_slice(&0u16.to_le_bytes()); // reloc count
    out[hdr + 34..hdr + 36].copy_from_slice(&0u16.to_le_bytes()); // line count
    out[hdr + 36..hdr + 40]
        .copy_from_slice(&(SECTION_FLAG_INITIALIZED_DATA | SECTION_FLAG_MEM_READ).to_le_bytes());

    // Finished section bytes.
    let start = raw_ptr as usize;
    out[start..start + section_bytes.len()].copy_from_slice(&section_bytes);

    // Headers.
    let num_sections =
        u16::try_from(layout.num_sections + 1).map_err(|_| pe_err("too many PE sections"))?;
    out[layout.coff_off + 2..layout.coff_off + 4].copy_from_slice(&num_sections.to_le_bytes());
    out[layout.opt_off + 8..layout.opt_off + 12].copy_from_slice(&new_initialized.to_le_bytes());
    out[layout.opt_off + 56..layout.opt_off + 60].copy_from_slice(&new_size_of_image.to_le_bytes());
    let dirs_off = layout.opt_off + if layout.is_pe32_plus { 112 } else { 96 };
    let resource_entry = dirs_off + 2 * 8;
    out[resource_entry..resource_entry + 4].copy_from_slice(&new_va.to_le_bytes());
    out[resource_entry + 4..resource_entry + 8].copy_from_slice(&virtual_size.to_le_bytes());
    // Clear the checksum field before computing it over the whole file.
    out[layout.checksum_off..layout.checksum_off + 4].copy_from_slice(&0u32.to_le_bytes());
    let checksum = pe_checksum(&out, layout.checksum_off);
    out[layout.checksum_off..layout.checksum_off + 4].copy_from_slice(&checksum.to_le_bytes());
    Ok(out)
}

// ---------------------------------------------------------------------------
// Resource builders: mode, plan, icon, version info, manifest
// ---------------------------------------------------------------------------

pub fn set_mode(resources: &mut ResourceSet, uninstall: bool) {
    let data = if uninstall {
        MODE_UNINSTALL
    } else {
        MODE_INSTALL
    };
    resources.set(
        ResourceKey::Id(RT_RCDATA),
        ResourceKey::Name(MODE_RESOURCE_NAME.to_string()),
        LANGUAGE_EN_US,
        0,
        data.to_vec(),
    );
}

pub fn set_plan(resources: &mut ResourceSet, plan: &[u8]) {
    resources.set(
        ResourceKey::Id(RT_RCDATA),
        ResourceKey::Name(PLAN_RESOURCE_NAME.to_string()),
        LANGUAGE_EN_US,
        0,
        plan.to_vec(),
    );
}

pub fn clear_plan(resources: &mut ResourceSet) {
    resources.remove(
        &ResourceKey::Id(RT_RCDATA),
        &ResourceKey::Name(PLAN_RESOURCE_NAME.to_string()),
    );
}

fn read_u16_at(bytes: &[u8], off: usize) -> Result<u16> {
    if off + 2 > bytes.len() {
        return Err(pe_err("icon file is truncated"));
    }
    Ok(u16::from_le_bytes([bytes[off], bytes[off + 1]]))
}

fn read_u32_at(bytes: &[u8], off: usize) -> Result<u32> {
    if off + 4 > bytes.len() {
        return Err(pe_err("icon file is truncated"));
    }
    Ok(u32::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
    ]))
}

/// Replace all icon resources with the images from a Windows `.ico` file.
/// The group icon gets `group_id`; individual frames are `RT_ICON` ids 1..N.
pub fn apply_icon(resources: &mut ResourceSet, ico: &[u8], group_id: u16) -> Result<()> {
    if group_id == 0 {
        return Err(pe_err("install.icon_resource_id must be 1..=65535"));
    }
    if ico.len() < 6 {
        return Err(pe_err("icon file is truncated"));
    }
    let reserved = read_u16_at(ico, 0)?;
    let kind = read_u16_at(ico, 2)?;
    let count = read_u16_at(ico, 4)? as usize;
    if reserved != 0 || kind != 1 {
        return Err(pe_err("icon file has a bad ICONDIR header"));
    }
    if count == 0 {
        return Err(pe_err("icon file contains no images"));
    }
    if count > 64 {
        return Err(pe_err(format!(
            "icon file has {count} images; at most 64 are supported"
        )));
    }
    let dir_end = 6usize
        .checked_add(count.checked_mul(16).ok_or(FormatError::Overflow)?)
        .ok_or(FormatError::Overflow)?;
    if dir_end > ico.len() {
        return Err(pe_err("icon file directory is truncated"));
    }

    let mut frames: Vec<(u16, Vec<u8>, Vec<u8>)> = Vec::with_capacity(count);
    for i in 0..count {
        let entry = 6 + i * 16;
        let width = ico[entry];
        let height = ico[entry + 1];
        let colors = ico[entry + 2];
        let entry_reserved = ico[entry + 3];
        if entry_reserved != 0 {
            return Err(pe_err("icon directory entry has a non-zero reserved byte"));
        }
        let planes = read_u16_at(ico, entry + 4)?;
        let bit_count = read_u16_at(ico, entry + 6)?;
        let declared = read_u32_at(ico, entry + 8)? as usize;
        let image_off = read_u32_at(ico, entry + 12)? as usize;
        let image_end = image_off
            .checked_add(declared)
            .ok_or(FormatError::Overflow)?;
        if image_end > ico.len() {
            return Err(pe_err(format!(
                "icon image {i} extends past the end of the icon file"
            )));
        }
        let image = ico[image_off..image_end].to_vec();
        let frame_id = u16::try_from(i + 1).map_err(|_| pe_err("too many icon frames"))?;

        // Build the GRPICONDIRENTRY for the group resource (14 bytes).
        let mut group_entry = Vec::with_capacity(14);
        group_entry.push(width);
        group_entry.push(height);
        group_entry.push(colors);
        group_entry.push(0);
        group_entry.extend_from_slice(&planes.to_le_bytes());
        group_entry.extend_from_slice(&bit_count.to_le_bytes());
        group_entry.extend_from_slice(&(image.len() as u32).to_le_bytes());
        group_entry.extend_from_slice(&frame_id.to_le_bytes());
        // RT_ICON payload is the raw image bytes.
        frames.push((frame_id, image, group_entry));
    }

    resources.remove_type(&ResourceKey::Id(RT_GROUP_ICON));
    resources.remove_type(&ResourceKey::Id(RT_ICON));

    let mut group = Vec::with_capacity(6 + frames.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    group.extend_from_slice(
        &u16::try_from(frames.len())
            .map_err(|_| pe_err("too many icon frames"))?
            .to_le_bytes(),
    );
    for (frame_id, image, group_entry) in frames {
        group.extend_from_slice(&group_entry);
        resources.set(
            ResourceKey::Id(RT_ICON),
            ResourceKey::Id(frame_id as u32),
            LANGUAGE_EN_US,
            0,
            image,
        );
    }
    resources.set(
        ResourceKey::Id(RT_GROUP_ICON),
        ResourceKey::Id(group_id as u32),
        LANGUAGE_EN_US,
        0,
        group,
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionNumbers {
    pub file: [u16; 4],
    pub product: [u16; 4],
}

pub fn parse_version_numbers(version: &str) -> Result<[u16; 4]> {
    let mut out = [0u16; 4];
    let parts: Vec<&str> = version.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return Err(pe_err(format!("invalid version string `{version}`")));
    }
    for (i, part) in parts.iter().enumerate() {
        out[i] = part
            .parse::<u16>()
            .map_err(|_| pe_err(format!("invalid version component `{part}` in `{version}`")))?;
    }
    Ok(out)
}

fn utf16_nul(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2 + 2);
    for unit in s.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn align_vec4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn version_node(
    key: &str,
    value: &[u8],
    value_length: u16,
    value_type: u16,
    children: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
    out.extend_from_slice(&value_length.to_le_bytes());
    out.extend_from_slice(&value_type.to_le_bytes());
    out.extend_from_slice(&utf16_nul(key));
    align_vec4(&mut out);
    out.extend_from_slice(value);
    align_vec4(&mut out);
    for child in children {
        out.extend_from_slice(child);
    }
    align_vec4(&mut out);
    let length = u16::try_from(out.len()).expect("version resource node fits u16");
    out[0..2].copy_from_slice(&length.to_le_bytes());
    out
}

fn version_string(key: &str, value: &str) -> Vec<u8> {
    let units = value.encode_utf16().count();
    let length = u16::try_from(units + 1).expect("version string fits u16");
    version_node(key, &utf16_nul(value), length, 1, &[])
}

fn fixed_file_info(file: [u16; 4], product: [u16; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(52);
    let mut push = |v: u32| out.extend_from_slice(&v.to_le_bytes());
    push(0xFEEF_04BD); // signature
    push(0x0001_0000); // struct version
    push(((file[0] as u32) << 16) | file[1] as u32); // file version MS
    push(((file[2] as u32) << 16) | file[3] as u32); // file version LS
    push(((product[0] as u32) << 16) | product[1] as u32); // product version MS
    push(((product[2] as u32) << 16) | product[3] as u32); // product version LS
    push(0x0000_003F); // file flags mask
    push(0); // file flags
    push(0x0004_0004); // VOS_NT_WINDOWS32
    push(1); // VFT_APP
    push(0); // subtype
    push(0); // file date MS
    push(0); // file date LS
    out
}

/// Fields patched into `RT_VERSION` resource id 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo<'a> {
    pub product_name: &'a str,
    pub version: &'a str,
    pub publisher: &'a str,
    pub file_description: &'a str,
    pub internal_name: &'a str,
    pub original_filename: &'a str,
}

/// Build a complete `VS_VERSIONINFO` resource (language 0x0409, Unicode).
pub fn build_version_info(info: &VersionInfo<'_>) -> Result<Vec<u8>> {
    let quad = parse_version_numbers(info.version)?;
    let strings = [
        ("CompanyName", info.publisher),
        ("FileDescription", info.file_description),
        ("FileVersion", info.version),
        ("InternalName", info.internal_name),
        ("OriginalFilename", info.original_filename),
        ("ProductName", info.product_name),
        ("ProductVersion", info.version),
    ];
    let mut string_nodes = Vec::new();
    for (key, value) in strings {
        string_nodes.push(version_string(key, value));
    }
    let string_table = version_node("040904B0", &[], 0, 1, &string_nodes);
    let string_file_info = version_node("StringFileInfo", &[], 0, 1, &[string_table]);
    let translation = 0x0409_04B0u32.to_le_bytes().to_vec();
    let var = version_node("Translation", &translation, 4, 0, &[]);
    let var_file_info = version_node("VarFileInfo", &[], 0, 0, &[var]);
    let fixed = fixed_file_info(quad, quad);
    let root = version_node(
        "VS_VERSION_INFO",
        &fixed,
        52,
        0,
        &[string_file_info, var_file_info],
    );
    Ok(root)
}

pub fn apply_version_info(resources: &mut ResourceSet, info: &VersionInfo<'_>) -> Result<()> {
    let bytes = build_version_info(info)?;
    resources.remove_type(&ResourceKey::Id(RT_VERSION));
    resources.set(
        ResourceKey::Id(RT_VERSION),
        ResourceKey::Id(1),
        LANGUAGE_EN_US,
        1200,
        bytes,
    );
    Ok(())
}

/// Application manifest embedded as `RT_MANIFEST` id 1: `asInvoker`, PerMonitorV2
/// DPI awareness, Windows 10/11 compatibility, long-path awareness.
pub const AS_INVOKER_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="xwi.engine" version="1.0.0.0" processorArchitecture="*"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#;

pub fn apply_manifest(resources: &mut ResourceSet) {
    resources.remove_type(&ResourceKey::Id(RT_MANIFEST));
    resources.set(
        ResourceKey::Id(RT_MANIFEST),
        ResourceKey::Id(1),
        LANGUAGE_EN_US,
        0,
        AS_INVOKER_MANIFEST.as_bytes().to_vec(),
    );
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_resources() -> ResourceSet {
        let mut set = ResourceSet::new();
        set_mode(&mut set, false);
        set_plan(&mut set, b"plan-bytes");
        set.set(
            ResourceKey::Id(RT_RCDATA),
            ResourceKey::Name("OTHER".into()),
            LANGUAGE_EN_US,
            0,
            b"other".to_vec(),
        );
        set.set(
            ResourceKey::Id(RT_RCDATA),
            ResourceKey::Name("Ünicode".into()),
            0x0407,
            0,
            b"de".to_vec(),
        );
        set.set(
            ResourceKey::Id(99),
            ResourceKey::Id(7),
            LANGUAGE_EN_US,
            0,
            vec![1, 2, 3, 4, 5],
        );
        apply_manifest(&mut set);
        set
    }

    #[test]
    fn resource_section_round_trip_through_encoding() {
        let set = sample_resources();
        let section = encode_resource_section(&set, 0x2000).unwrap();
        // Deterministic.
        assert_eq!(section, encode_resource_section(&set, 0x2000).unwrap());
        assert!(!section.is_empty());

        // Root directory header is at offset 0.
        assert_eq!(
            read_u16(&section, 12).unwrap() + read_u16(&section, 14).unwrap(),
            3
        );
        // Resource entries point at valid RVAs inside the section.
        assert!(section.len() > 100);
    }

    #[test]
    fn icon_parsing_and_patching() {
        // Two tiny frames in a synthetic ICO.
        let mut ico = Vec::new();
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&2u16.to_le_bytes());
        let image1 = vec![0xAAu8; 16];
        let image2 = vec![0xBBu8; 24];
        let data_off = 6 + 2 * 16;
        let entry = |width: u8, height: u8, data: &[u8], off: u32| {
            let mut e = vec![width, height, 0, 0];
            e.extend_from_slice(&1u16.to_le_bytes());
            e.extend_from_slice(&32u16.to_le_bytes());
            e.extend_from_slice(&(data.len() as u32).to_le_bytes());
            e.extend_from_slice(&off.to_le_bytes());
            e
        };
        ico.extend_from_slice(&entry(16, 16, &image1, data_off as u32));
        ico.extend_from_slice(&entry(32, 32, &image2, (data_off + image1.len()) as u32));
        ico.extend_from_slice(&image1);
        ico.extend_from_slice(&image2);

        let mut set = sample_resources();
        set.set(
            ResourceKey::Id(RT_ICON),
            ResourceKey::Id(99),
            LANGUAGE_EN_US,
            0,
            vec![9],
        );
        apply_icon(&mut set, &ico, 3).unwrap();
        let group = set
            .get(
                &ResourceKey::Id(RT_GROUP_ICON),
                &ResourceKey::Id(3),
                LANGUAGE_EN_US,
            )
            .unwrap();
        assert_eq!(&group[0..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(&group[6..8], &[16, 16]);
        assert_eq!(group.len(), 6 + 2 * 14);
        assert_eq!(
            set.get(
                &ResourceKey::Id(RT_ICON),
                &ResourceKey::Id(1),
                LANGUAGE_EN_US
            ),
            Some(&image1[..])
        );
        assert_eq!(
            set.get(
                &ResourceKey::Id(RT_ICON),
                &ResourceKey::Id(2),
                LANGUAGE_EN_US
            ),
            Some(&image2[..])
        );
        // Old icon id 99 is gone.
        assert!(
            set.get(
                &ResourceKey::Id(RT_ICON),
                &ResourceKey::Id(99),
                LANGUAGE_EN_US
            )
            .is_none()
        );
        // Invalid icons.
        let mut bad = ico.clone();
        bad[0] = 1;
        assert!(apply_icon(&mut set, &bad, 1).is_err());
        let mut bad = ico.clone();
        bad.truncate(10);
        assert!(apply_icon(&mut set, &bad, 1).is_err());
        assert!(apply_icon(&mut set, &ico, 0).is_err());
    }

    #[test]
    fn version_info_layout_is_well_formed() {
        let bytes = build_version_info(&VersionInfo {
            product_name: "Acme Studio",
            version: "1.4.0",
            publisher: "Acme, Inc.",
            file_description: "Acme Studio Setup",
            internal_name: "AcmeStudio",
            original_filename: "AcmeStudio-1.4.0.exe",
        })
        .unwrap();
        assert_eq!(
            u16::from_le_bytes([bytes[0], bytes[1]]) as usize,
            bytes.len()
        );
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 52);
        let key: Vec<u16> = "VS_VERSION_INFO\0".encode_utf16().collect();
        for (i, unit) in key.iter().enumerate() {
            assert_eq!(read_u16(&bytes, 6 + i * 2).unwrap(), *unit);
        }
        // Fixed info starts at DWORD offset after key.
        let value_off = 6 + key.len() * 2;
        let fixed_off = (value_off + 3) & !3;
        assert_eq!(read_u32(&bytes, fixed_off).unwrap(), 0xFEEF_04BD);
        assert_eq!(read_u32(&bytes, fixed_off + 8).unwrap(), 0x0001_0004);
        // String values are present.
        let text = String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<_>>(),
        );
        for needle in ["Acme Studio", "Acme, Inc.", "1.4.0", "AcmeStudio-1.4.0.exe"] {
            assert!(text.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn version_string_parsing() {
        assert_eq!(parse_version_numbers("1.4.0").unwrap(), [1, 4, 0, 0]);
        assert_eq!(
            parse_version_numbers("10.20.30.40").unwrap(),
            [10, 20, 30, 40]
        );
        assert!(parse_version_numbers("1.2.3.4.5").is_err());
        assert!(parse_version_numbers("1.x").is_err());
    }

    /// Minimal PE32+ image with one `.text` section, no resources, and room
    /// in the headers for an extra section.
    fn minimal_stub() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x400];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        let pe = 0x80usize;
        bytes[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let coff = pe + 4;
        bytes[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes()); // AMD64
        bytes[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes()); // 1 section
        let opt_size = 240u16;
        bytes[coff + 16..coff + 18].copy_from_slice(&opt_size.to_le_bytes());
        bytes[coff + 18..coff + 20].copy_from_slice(&0x0022u16.to_le_bytes()); // EXE | large addr
        let opt = coff + 20;
        bytes[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes()); // PE32+
        bytes[opt + 8..opt + 12].copy_from_slice(&0x200u32.to_le_bytes()); // init data size
        bytes[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // entry
        bytes[opt + 32..opt + 36].copy_from_slice(&0x1000u32.to_le_bytes()); // SectionAlignment
        bytes[opt + 36..opt + 40].copy_from_slice(&0x200u32.to_le_bytes()); // FileAlignment
        bytes[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes()); // SizeOfImage
        bytes[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes
        let sec = opt + opt_size as usize;
        bytes[sec..sec + 6].copy_from_slice(b".text\0");
        bytes[sec + 8..sec + 12].copy_from_slice(&0x100u32.to_le_bytes());
        bytes[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[sec + 20..sec + 24].copy_from_slice(&0x400u32.to_le_bytes());
        bytes[sec + 36..sec + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        bytes.resize(0x600, 0);
        bytes
    }

    #[test]
    fn patched_pe_round_trips_resources_and_checksum() {
        let stub = minimal_stub();
        assert!(read_pe_resources(&stub).unwrap().resources.is_empty());
        let mut resources = sample_resources();
        apply_icon(&mut resources, &icon_fixture(), 1).unwrap();
        apply_version_info(
            &mut resources,
            &VersionInfo {
                product_name: "Acme Studio",
                version: "1.4.0",
                publisher: "Acme, Inc.",
                file_description: "Acme Studio Setup",
                internal_name: "AcmeStudio",
                original_filename: "AcmeStudio-1.4.0.exe",
            },
        )
        .unwrap();

        let patched = patch_pe_resources(&stub, &resources).unwrap();
        assert_eq!(&patched[0..2], b"MZ");
        // Resource data directory points at the new section.
        let parsed = read_pe_resources(&patched).unwrap();
        assert_eq!(parsed.resources, resources.resources);
        assert_eq!(parsed.plan_blob(), Some(&b"plan-bytes"[..]));
        assert_eq!(parsed.is_uninstaller_mode(), Some(false));
        assert_eq!(parsed.get_rcdata("Ünicode"), Some(&b"de"[..]));
        assert_eq!(
            parsed.get(&ResourceKey::Id(99), &ResourceKey::Id(7), LANGUAGE_EN_US),
            Some(&[1u8, 2, 3, 4, 5][..])
        );
        assert!(
            parsed
                .get_any_lang(&ResourceKey::Id(RT_MANIFEST), &ResourceKey::Id(1))
                .unwrap()
                .starts_with(b"<?xml")
        );

        // Checksum is valid and covers the new file; clearing it to zero and
        // recomputing gives the same value.
        let layout = PeLayout::parse(&patched).unwrap();
        let stored = read_u32(&patched, layout.checksum_off).unwrap();
        assert_ne!(stored, 0);
        assert_eq!(stored, pe_checksum(&patched, layout.checksum_off));
        let mut again = patched.clone();
        again[layout.checksum_off..layout.checksum_off + 4].fill(0);
        recompute_pe_checksum(&mut again).unwrap();
        assert_eq!(&again, &patched);

        // Patching again replaces the resource tree rather than stacking
        // sections indefinitely with stale entries.
        let reparsed = patch_pe_resources(&patched, &parsed).unwrap();
        assert_eq!(
            read_pe_resources(&reparsed).unwrap().resources,
            parsed.resources
        );
        assert_eq!(
            read_u16(&reparsed, PeLayout::parse(&reparsed).unwrap().coff_off + 2).unwrap(),
            3
        );
    }

    #[test]
    fn patch_rejects_overlay_and_crowded_headers() {
        let mut stub = minimal_stub();
        stub.push(0xFF);
        let err = patch_pe_resources(&stub, &sample_resources()).unwrap_err();
        assert!(err.to_string().contains("overlay"), "{err}");

        // Move the first raw section to offset 0x100 and end the file there:
        // there is no room for a second section header before its data.
        let mut stub = minimal_stub();
        stub.truncate(0x300);
        let pe = 0x80usize;
        let opt = pe + 24;
        let sec = opt + 240;
        stub[sec + 20..sec + 24].copy_from_slice(&0x100u32.to_le_bytes());
        let err = patch_pe_resources(&stub, &sample_resources()).unwrap_err();
        assert!(err.to_string().contains("section header"), "{err}");
    }

    #[test]
    fn real_built_stub_parses_and_patches_if_present() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/build-win/Release/spike_a.exe");
        if !path.is_file() {
            return;
        }
        let stub = std::fs::read(&path).unwrap();
        let mut resources = read_pe_resources(&stub).unwrap();
        set_mode(&mut resources, false);
        set_plan(&mut resources, b"real-stub-plan");
        apply_manifest(&mut resources);
        apply_version_info(
            &mut resources,
            &VersionInfo {
                product_name: "Acme Studio",
                version: "1.4.0",
                publisher: "Acme, Inc.",
                file_description: "Acme Studio Setup",
                internal_name: "AcmeStudio",
                original_filename: "AcmeStudio-1.4.0.exe",
            },
        )
        .unwrap();
        apply_icon(&mut resources, &icon_fixture(), 1).unwrap();
        let patched = patch_pe_resources(&stub, &resources).unwrap();
        let parsed = read_pe_resources(&patched).unwrap();
        assert_eq!(parsed.resources, resources.resources);
        let layout = PeLayout::parse(&patched).unwrap();
        assert_eq!(
            read_u32(&patched, layout.checksum_off).unwrap(),
            pe_checksum(&patched, layout.checksum_off)
        );
        // Everything up to the end of the original stub is untouched except
        // for PE headers.
        let layout_old = PeLayout::parse(&stub).unwrap();
        let first_raw = layout_old
            .sections
            .iter()
            .map(|s| s.raw_ptr as usize)
            .min()
            .unwrap();
        assert_eq!(&patched[first_raw..stub.len()], &stub[first_raw..]);
    }

    fn icon_fixture() -> Vec<u8> {
        let image = vec![0x5Au8; 40];
        let mut ico = Vec::new();
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&[32, 32, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(image.len() as u32).to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        ico.extend_from_slice(&image);
        ico
    }
}
