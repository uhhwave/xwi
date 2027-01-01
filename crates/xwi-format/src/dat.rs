//! `unins000.dat` — the per-install state written next to `unins000.exe`
//! (see `specs/build-and-sign.md`). The signed uninstaller binary never
//! mutates; everything app-specific lives here.
//!
//! Layout (all little-endian, packed):
//!
//! ```text
//! header (16 bytes): "XWIDAT1\0" | version u16 (=2) | flags u16 | payload_size u32
//! payload (payload_size bytes): sequence of TLV section records
//!   tag 1 journal, 2 arp, 3 overrides, 4 options (each version 1)
//! ```
//!
//! Version 2 widens override theme tokens from tags 1..=30 to 1..=40 so the
//! uninstaller receives the v2/v2.1 theme (light/dark variants, type sizes,
//! layout flags, component geometry, motion extras and branding). Tag numbers
//! above a reader's known range are skipped, so newer writers stay readable
//! within version 2; older readers refuse version 1.
//!
//! Flags: bit 0 `COMMITTED` is set only after every journal entry has been
//! applied and the file flushed; an uncommitted file is an incomplete
//! install that the uninstaller offers to repair/roll back.

use crate::error::{FormatError, Result};
use crate::plan::{Hive, Scope};
use crate::wire::{self, Reader, Tlv, put_bytes, put_str, put_tlv1};

pub const DAT_MAGIC: &[u8; 8] = b"XWIDAT1\0";
pub const DAT_VERSION: u16 = 2;
pub const DAT_HEADER_SIZE: usize = 16;
pub const DAT_FLAG_COMMITTED: u16 = 1 << 0;

pub const SECTION_JOURNAL: u16 = 1;
pub const SECTION_ARP: u16 = 2;
pub const SECTION_OVERRIDES: u16 = 3;
pub const SECTION_OPTIONS: u16 = 4;

/// One side effect performed by the installer, recorded so it can be undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalEntry {
    /// A file we wrote (absolute path, size, BLAKE3 of the bytes written).
    File {
        path: String,
        size: u64,
        hash: [u8; 32],
    },
    /// A registry value or key we created/modified.
    Registry {
        hive: Hive,
        key: String,
        /// Empty for the key's default value.
        value_name: String,
        /// True when the value did not exist before (delete on uninstall).
        created_value: bool,
        /// True when this install created the key itself (delete key if empty).
        created_key: bool,
    },
    /// A shortcut file we created (absolute `.lnk` path).
    Shortcut { path: String },
    /// A directory we created (absolute path).
    Directory { path: String },
    /// A file replaced by an upgrade: `path` is the target, `backup` held the
    /// previous bytes. Rolling back deletes `path` and moves `backup` back.
    Restore { path: String, backup: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Journal {
    pub entries: Vec<JournalEntry>,
}

/// Apps & Features registration details.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArpInfo {
    pub display_name: String,
    pub version: String,
    pub publisher: String,
    /// Icon reference, e.g. `C:\...\app.exe,0` or empty.
    pub icon: String,
    /// Expanded install directory (absolute).
    pub install_location: String,
}

/// Strings and theme tokens carried into the uninstaller UI; the engine's
/// built-in uninstall scene (ID 7) reads them, so the signed uninstaller
/// never needs a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overrides {
    pub window_title: String,
    pub rtl: bool,
    /// `(string_id, text)`; lookup uses the same derived IDs as the plan.
    pub strings: Vec<(u32, String)>,
    /// `(theme token tag, value bytes)` using the plan theme tag numbers
    /// (1..=40). Unknown tags are skipped by readers.
    pub theme_tokens: Vec<(u16, Vec<u8>)>,
}

impl Default for Overrides {
    fn default() -> Self {
        Self {
            window_title: String::new(),
            rtl: false,
            strings: Vec::new(),
            theme_tokens: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    pub scope: Scope,
    /// Expanded path of the executable to launch, or empty.
    pub launch: String,
    /// 0 = off, 1 = on.
    pub telemetry: u8,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            scope: Scope::PerUser,
            launch: String::new(),
            telemetry: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallData {
    pub committed: bool,
    pub journal: Journal,
    pub arp: ArpInfo,
    pub overrides: Overrides,
    pub options: InstallOptions,
}

impl UninstallData {
    pub fn new(arp: ArpInfo, options: InstallOptions) -> Self {
        Self {
            committed: false,
            journal: Journal::default(),
            arp,
            overrides: Overrides::default(),
            options,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.options.telemetry > 1 {
            return Err(FormatError::InvalidValue {
                field: "options.telemetry",
                value: self.options.telemetry.to_string(),
            });
        }
        for (tag, _) in &self.overrides.theme_tokens {
            if !(1..=40).contains(tag) {
                return Err(FormatError::InvalidValue {
                    field: "overrides.theme_token",
                    value: tag.to_string(),
                });
            }
        }
        let mut seen = std::collections::HashSet::new();
        for (id, _) in &self.overrides.strings {
            if !seen.insert(*id) {
                return Err(FormatError::Duplicate {
                    what: "override string_id",
                    value: id.to_string(),
                });
            }
        }
        for entry in &self.journal.entries {
            match entry {
                JournalEntry::File { path, .. }
                | JournalEntry::Shortcut { path }
                | JournalEntry::Directory { path }
                | JournalEntry::Restore { path, .. }
                    if path.is_empty() =>
                {
                    return Err(FormatError::InvalidValue {
                        field: "journal.path",
                        value: "empty".to_string(),
                    });
                }
                JournalEntry::Restore { backup, .. } if backup.is_empty() => {
                    return Err(FormatError::InvalidValue {
                        field: "journal.restore.backup",
                        value: "empty".to_string(),
                    });
                }
                JournalEntry::Registry { key, .. } if key.is_empty() => {
                    return Err(FormatError::InvalidValue {
                        field: "journal.registry.key",
                        value: "empty".to_string(),
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Encoding helpers
// ---------------------------------------------------------------------------

fn str_field(value: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() + 4);
    put_str(&mut out, value);
    out
}

fn u16_field(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

fn encode_journal(journal: &Journal) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in &journal.entries {
        match entry {
            JournalEntry::File { path, size, hash } => {
                let mut p = Vec::new();
                put_str(&mut p, path);
                p.extend_from_slice(&size.to_le_bytes());
                p.extend_from_slice(hash);
                put_tlv1(&mut out, 1, &p);
            }
            JournalEntry::Registry {
                hive,
                key,
                value_name,
                created_value,
                created_key,
            } => {
                let mut p = Vec::new();
                p.extend_from_slice(&hive.to_u16().to_le_bytes());
                put_str(&mut p, key);
                put_str(&mut p, value_name);
                p.push(u8::from(*created_value));
                p.push(u8::from(*created_key));
                put_tlv1(&mut out, 2, &p);
            }
            JournalEntry::Shortcut { path } => put_tlv1(&mut out, 3, &str_field(path)),
            JournalEntry::Directory { path } => put_tlv1(&mut out, 4, &str_field(path)),
            JournalEntry::Restore { path, backup } => {
                let mut p = Vec::new();
                put_str(&mut p, path);
                put_str(&mut p, backup);
                put_tlv1(&mut out, 5, &p);
            }
        }
    }
    out
}

fn decode_journal(payload: &[u8]) -> Result<Journal> {
    let mut r = Reader::new(payload);
    let mut entries = Vec::new();
    while let Some(record) = r.tlv()? {
        if record.version != 1 {
            continue;
        }
        let mut fr = Reader::new(record.payload);
        let entry = match record.tag {
            1 => {
                let path = fr.string()?.to_string();
                let size = fr.u64()?;
                let raw = fr.take(32)?;
                let mut hash = [0u8; 32];
                hash.copy_from_slice(raw);
                JournalEntry::File { path, size, hash }
            }
            2 => {
                let hive = Hive::from_u16(fr.u16()?)?;
                let key = fr.string()?.to_string();
                let value_name = fr.string()?.to_string();
                let created_value = fr.u8()? != 0;
                let created_key = fr.u8()? != 0;
                JournalEntry::Registry {
                    hive,
                    key,
                    value_name,
                    created_value,
                    created_key,
                }
            }
            3 => JournalEntry::Shortcut {
                path: fr.string()?.to_string(),
            },
            4 => JournalEntry::Directory {
                path: fr.string()?.to_string(),
            },
            5 => {
                let path = fr.string()?.to_string();
                let backup = fr.string()?.to_string();
                JournalEntry::Restore { path, backup }
            }
            other => {
                return Err(FormatError::InvalidValue {
                    field: "journal.entry.tag",
                    value: other.to_string(),
                });
            }
        };
        if !fr.is_empty() {
            return Err(FormatError::TrailingBytes("journal.entry"));
        }
        entries.push(entry);
    }
    Ok(Journal { entries })
}

fn encode_arp(arp: &ArpInfo) -> Vec<u8> {
    let mut out = Vec::new();
    put_tlv1(&mut out, 1, &str_field(&arp.display_name));
    put_tlv1(&mut out, 2, &str_field(&arp.version));
    put_tlv1(&mut out, 3, &str_field(&arp.publisher));
    put_tlv1(&mut out, 4, &str_field(&arp.icon));
    put_tlv1(&mut out, 5, &str_field(&arp.install_location));
    out
}

fn decode_arp(payload: &[u8]) -> Result<ArpInfo> {
    let fields = Reader::new(payload).tlvs()?;
    Ok(ArpInfo {
        display_name: wire::req_str(&fields, 1, "arp.display_name")?.to_string(),
        version: wire::req_str(&fields, 2, "arp.version")?.to_string(),
        publisher: wire::req_str(&fields, 3, "arp.publisher")?.to_string(),
        icon: wire::req_str(&fields, 4, "arp.icon")?.to_string(),
        install_location: wire::req_str(&fields, 5, "arp.install_location")?.to_string(),
    })
}

fn encode_overrides(ov: &Overrides) -> Vec<u8> {
    let mut out = Vec::new();
    put_tlv1(&mut out, 1, &str_field(&ov.window_title));
    put_tlv1(&mut out, 2, &[u8::from(ov.rtl)]);
    for (id, text) in &ov.strings {
        let mut p = Vec::new();
        p.extend_from_slice(&id.to_le_bytes());
        put_str(&mut p, text);
        put_tlv1(&mut out, 3, &p);
    }
    for (tag, value) in &ov.theme_tokens {
        let mut p = Vec::new();
        p.extend_from_slice(&tag.to_le_bytes());
        put_bytes(&mut p, value);
        put_tlv1(&mut out, 4, &p);
    }
    out
}

fn decode_overrides(payload: &[u8]) -> Result<Overrides> {
    let fields: Vec<Tlv<'_>> = Reader::new(payload).tlvs()?;
    let window_title = wire::req_str(&fields, 1, "overrides.window_title")?.to_string();
    let rtl = match wire::find(&fields, 2, "overrides.rtl")? {
        Some(p) if p.len() == 1 => p[0] != 0,
        Some(_) => {
            return Err(FormatError::FieldSize {
                field: "overrides.rtl",
                expected: 1,
                actual: fields
                    .iter()
                    .find(|f| f.tag == 2 && f.version == 1)
                    .map(|f| f.payload.len())
                    .unwrap_or(0),
            });
        }
        None => false,
    };
    let mut strings = Vec::new();
    let mut theme_tokens = Vec::new();
    for field in &fields {
        if field.version != 1 {
            continue;
        }
        match field.tag {
            3 => {
                let mut r = Reader::new(field.payload);
                let id = r.u32()?;
                let text = r.string()?.to_string();
                if !r.is_empty() {
                    return Err(FormatError::TrailingBytes("overrides.string"));
                }
                strings.push((id, text));
            }
            4 => {
                let mut r = Reader::new(field.payload);
                let tag = r.u16()?;
                let value = r.bytes()?.to_vec();
                if !r.is_empty() {
                    return Err(FormatError::TrailingBytes("overrides.theme_token"));
                }
                if (1..=40).contains(&tag) {
                    theme_tokens.push((tag, value));
                }
            }
            _ => {}
        }
    }
    Ok(Overrides {
        window_title,
        rtl,
        strings,
        theme_tokens,
    })
}

fn encode_options(options: &InstallOptions) -> Vec<u8> {
    let mut out = Vec::new();
    put_tlv1(&mut out, 1, &u16_field(options.scope.to_u16()));
    put_tlv1(&mut out, 2, &str_field(&options.launch));
    put_tlv1(&mut out, 3, &[options.telemetry]);
    out
}

fn decode_options(payload: &[u8]) -> Result<InstallOptions> {
    let fields = Reader::new(payload).tlvs()?;
    let scope = Scope::from_u16(wire::req_u16(&fields, 1, "options.scope")?)?;
    let launch = wire::req_str(&fields, 2, "options.launch")?.to_string();
    let telemetry = match wire::find(&fields, 3, "options.telemetry")? {
        Some([v]) => *v,
        Some(p) => {
            return Err(FormatError::FieldSize {
                field: "options.telemetry",
                expected: 1,
                actual: p.len(),
            });
        }
        None => 0,
    };
    Ok(InstallOptions {
        scope,
        launch,
        telemetry,
    })
}

impl UninstallData {
    pub fn encode(&self) -> Vec<u8> {
        let mut payload = Vec::new();
        put_tlv1(
            &mut payload,
            SECTION_JOURNAL,
            &encode_journal(&self.journal),
        );
        put_tlv1(&mut payload, SECTION_ARP, &encode_arp(&self.arp));
        put_tlv1(
            &mut payload,
            SECTION_OVERRIDES,
            &encode_overrides(&self.overrides),
        );
        put_tlv1(
            &mut payload,
            SECTION_OPTIONS,
            &encode_options(&self.options),
        );
        let mut out = Vec::with_capacity(DAT_HEADER_SIZE + payload.len());
        out.extend_from_slice(DAT_MAGIC);
        out.extend_from_slice(&DAT_VERSION.to_le_bytes());
        let flags: u16 = if self.committed {
            DAT_FLAG_COMMITTED
        } else {
            0
        };
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < DAT_HEADER_SIZE {
            return Err(FormatError::Truncated {
                offset: bytes.len(),
                needed: DAT_HEADER_SIZE - bytes.len(),
            });
        }
        if &bytes[0..8] != DAT_MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != DAT_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        let flags = u16::from_le_bytes([bytes[10], bytes[11]]);
        if flags & !DAT_FLAG_COMMITTED != 0 {
            return Err(FormatError::InvalidValue {
                field: "dat.flags",
                value: flags.to_string(),
            });
        }
        let payload_size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let payload = &bytes[DAT_HEADER_SIZE..];
        if payload.len() < payload_size {
            return Err(FormatError::Truncated {
                offset: DAT_HEADER_SIZE + payload.len(),
                needed: payload_size - payload.len(),
            });
        }
        if payload.len() > payload_size {
            return Err(FormatError::TrailingBytes("dat"));
        }

        let mut r = Reader::new(payload);
        let mut journal = None;
        let mut arp = None;
        let mut overrides = None;
        let mut options = None;
        while let Some(record) = r.tlv()? {
            if record.version != 1 {
                continue;
            }
            match record.tag {
                SECTION_JOURNAL => {
                    if journal.is_some() {
                        return Err(FormatError::DuplicateField("dat.journal"));
                    }
                    journal = Some(decode_journal(record.payload)?);
                }
                SECTION_ARP => {
                    if arp.is_some() {
                        return Err(FormatError::DuplicateField("dat.arp"));
                    }
                    arp = Some(decode_arp(record.payload)?);
                }
                SECTION_OVERRIDES => {
                    if overrides.is_some() {
                        return Err(FormatError::DuplicateField("dat.overrides"));
                    }
                    overrides = Some(decode_overrides(record.payload)?);
                }
                SECTION_OPTIONS => {
                    if options.is_some() {
                        return Err(FormatError::DuplicateField("dat.options"));
                    }
                    options = Some(decode_options(record.payload)?);
                }
                _ => {} // unknown section tag: skip
            }
        }
        let data = UninstallData {
            committed: flags & DAT_FLAG_COMMITTED != 0,
            journal: journal.ok_or(FormatError::MissingField("dat.journal"))?,
            arp: arp.ok_or(FormatError::MissingField("dat.arp"))?,
            overrides: overrides.unwrap_or_default(),
            options: options.ok_or(FormatError::MissingField("dat.options"))?,
        };
        data.validate()?;
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> UninstallData {
        UninstallData {
            committed: true,
            journal: Journal {
                entries: vec![
                    JournalEntry::Directory {
                        path: "C:\\Users\\me\\AppData\\Local\\Programs\\Acme Studio".into(),
                    },
                    JournalEntry::File {
                        path: "C:\\Users\\me\\AppData\\Local\\Programs\\Acme Studio\\AcmeStudio.exe".into(),
                        size: 123_456,
                        hash: *blake3::hash(b"exe").as_bytes(),
                    },
                    JournalEntry::Registry {
                        hive: Hive::Hkcu,
                        key: "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\com.acme.studio".into(),
                        value_name: "DisplayName".into(),
                        created_value: true,
                        created_key: true,
                    },
                    JournalEntry::Shortcut {
                        path: "C:\\Users\\me\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Acme Studio.lnk".into(),
                    },
                ],
            },
            arp: ArpInfo {
                display_name: "Acme Studio".into(),
                version: "1.4.0".into(),
                publisher: "Acme, Inc.".into(),
                icon: "C:\\Users\\me\\AppData\\Local\\Programs\\Acme Studio\\AcmeStudio.exe,0".into(),
                install_location: "C:\\Users\\me\\AppData\\Local\\Programs\\Acme Studio".into(),
            },
            overrides: Overrides {
                window_title: "Uninstall Acme Studio".into(),
                rtl: false,
                strings: vec![(42, "Uninstall".into())],
                theme_tokens: vec![(1, vec![11, 10, 18, 255]), (11, 8.0f32.to_le_bytes().to_vec())],
            },
            options: InstallOptions {
                scope: Scope::PerUser,
                launch: "C:\\Users\\me\\AppData\\Local\\Programs\\Acme Studio\\AcmeStudio.exe".into(),
                telemetry: 0,
            },
        }
    }

    #[test]
    fn round_trip() {
        let data = sample();
        data.validate().unwrap();
        let bytes = data.encode();
        assert_eq!(&bytes[0..8], DAT_MAGIC);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), DAT_VERSION);
        assert_eq!(DAT_VERSION, 2);
        assert_eq!(
            u16::from_le_bytes([bytes[10], bytes[11]]),
            DAT_FLAG_COMMITTED
        );
        let payload_size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(payload_size, bytes.len() - DAT_HEADER_SIZE);
        let decoded = UninstallData::decode(&bytes).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(decoded.encode(), bytes);
    }

    #[test]
    fn uncommitted_and_defaults_round_trip() {
        let mut data = sample();
        data.committed = false;
        data.overrides = Overrides::default();
        data.journal = Journal::default();
        let bytes = data.encode();
        let decoded = UninstallData::decode(&bytes).unwrap();
        assert!(!decoded.committed);
        assert!(decoded.journal.entries.is_empty());
        assert_eq!(decoded.overrides, Overrides::default());
    }

    #[test]
    fn rejects_bad_header_and_truncation() {
        let bytes = sample().encode();
        let mut bad = bytes.clone();
        bad[0] = b'Y';
        assert_eq!(UninstallData::decode(&bad), Err(FormatError::BadMagic));
        let mut bad = bytes.clone();
        bad[8] = 3; // version 2 is current; 3 is unknown
        assert_eq!(
            UninstallData::decode(&bad),
            Err(FormatError::UnsupportedVersion(3))
        );
        let mut v1 = bytes.clone();
        v1[8] = 1; // v1 readers had tags 1..=30 only
        assert_eq!(
            UninstallData::decode(&v1),
            Err(FormatError::UnsupportedVersion(1))
        );
        let mut bad = bytes.clone();
        bad[10] = 0x80;
        assert!(matches!(
            UninstallData::decode(&bad),
            Err(FormatError::InvalidValue { .. })
        ));
        // Truncations: header and payload.
        for cut in [0, 5, 15, 17, bytes.len() - 1] {
            assert!(UninstallData::decode(&bytes[..cut]).is_err(), "cut {cut}");
        }
        // Trailing bytes after payload_size are rejected.
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(matches!(
            UninstallData::decode(&extra),
            Err(FormatError::TrailingBytes("dat"))
        ));
    }

    #[test]
    fn skips_unknown_sections_and_tokens_but_rejects_missing_required() {
        // Append an unknown section record with version 1 to the payload.
        let data = sample();
        let mut blob = data.encode();
        let mut payload = blob.split_off(DAT_HEADER_SIZE);
        let mut unknown = Vec::new();
        put_tlv1(&mut unknown, 99, b"future stuff");
        payload.extend_from_slice(&unknown);
        blob.extend_from_slice(&payload);
        let size = (payload.len() as u32).to_le_bytes();
        blob[12..16].copy_from_slice(&size);
        let decoded = UninstallData::decode(&blob).unwrap();
        assert_eq!(decoded, data);

        // Remove the arp section: required, so decoding fails.
        let mut missing = Vec::new();
        put_tlv1(
            &mut missing,
            SECTION_JOURNAL,
            &encode_journal(&data.journal),
        );
        put_tlv1(
            &mut missing,
            SECTION_OPTIONS,
            &encode_options(&data.options),
        );
        let mut header = data.encode()[..DAT_HEADER_SIZE].to_vec();
        header[12..16].copy_from_slice(&(missing.len() as u32).to_le_bytes());
        header.extend_from_slice(&missing);
        assert_eq!(
            UninstallData::decode(&header),
            Err(FormatError::MissingField("dat.arp"))
        );

        // Theme tags 31..=40 travel in v2 (drag feel is tag 40).
        let mut ov = data.overrides.clone();
        ov.theme_tokens.push((31, vec![1, 2]));
        ov.theme_tokens.push((35, vec![3, 4]));
        ov.theme_tokens.push((36, vec![5; 10]));
        ov.theme_tokens.push((39, vec![6, 7, 8, 9]));
        let mut d = data.clone();
        d.overrides = ov.clone();
        d.validate().unwrap();
        let round = UninstallData::decode(&d.encode()).unwrap();
        assert!(round.overrides.theme_tokens.iter().any(|(t, _)| *t == 35));
        assert!(round.overrides.theme_tokens.iter().any(|(t, _)| *t == 39));
        ov.theme_tokens.push((41, vec![5]));
        d.overrides = ov;
        assert!(matches!(
            d.validate(),
            Err(FormatError::InvalidValue {
                field: "overrides.theme_token",
                ..
            })
        ));
        let mut d = data.clone();
        d.options.telemetry = 2;
        assert!(matches!(
            d.validate(),
            Err(FormatError::InvalidValue {
                field: "options.telemetry",
                ..
            })
        ));
    }

    #[test]
    fn mutation_never_panics() {
        let bytes = sample().encode();
        for i in 0..bytes.len() {
            for v in [0x00, 0xFF, 0x7F, 0x80] {
                let mut m = bytes.clone();
                m[i] = v;
                let _ = UninstallData::decode(&m);
            }
        }
        for cut in 0..bytes.len() {
            let _ = UninstallData::decode(&bytes[..cut]);
        }
    }
}
