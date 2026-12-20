use thiserror::Error;

/// Every failure while reading, writing, or validating an xWI structure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FormatError {
    #[error("unexpected end of data at offset {offset}: needed {needed} more byte(s)")]
    Truncated { offset: usize, needed: usize },

    #[error("invalid UTF-8 in field `{0}`")]
    InvalidUtf8(&'static str),

    #[error("bad magic")]
    BadMagic,

    #[error("unsupported plan version {0}")]
    UnsupportedVersion(u16),

    #[error("reserved header field is not zero")]
    ReservedNotZero,

    #[error("blob_size {blob_size} exceeds the containing buffer ({available} bytes)")]
    BlobTooLarge { blob_size: usize, available: usize },

    #[error(
        "section `{section}` lies outside the blob (offset {offset}, length {length}, blob {blob_size})"
    )]
    SectionOutOfBounds {
        section: &'static str,
        offset: usize,
        length: usize,
        blob_size: usize,
    },

    #[error("offset arithmetic overflow")]
    Overflow,

    #[error("regions overlap: {a} and {b}")]
    Overlap { a: &'static str, b: &'static str },

    #[error("section `{section}` has unsupported version {version}")]
    SectionVersion { section: &'static str, version: u16 },

    #[error("missing required field `{0}`")]
    MissingField(&'static str),

    #[error("duplicate field `{0}`")]
    DuplicateField(&'static str),

    #[error("field `{field}` has the wrong size: expected {expected}, got {actual}")]
    FieldSize {
        field: &'static str,
        expected: usize,
        actual: usize,
    },

    #[error("field `{field}` has invalid value {value}")]
    InvalidValue { field: &'static str, value: String },

    #[error("duplicate {what} `{value}`")]
    Duplicate { what: &'static str, value: String },

    #[error("unresolved {what}: `{value}`")]
    Unresolved { what: &'static str, value: String },

    #[error("entries of `{what}` are not sorted")]
    NotSorted { what: &'static str },

    #[error("invalid path `{path}`: {reason}")]
    InvalidPath { path: String, reason: &'static str },

    #[error("trailing bytes in field `{0}`")]
    TrailingBytes(&'static str),

    #[error("non-finite float in field `{0}`")]
    NonFinite(&'static str),

    #[error("{0}")]
    Manifest(String),

    #[error("build error: {0}")]
    Build(String),

    #[error("PE error: {0}")]
    Pe(String),

    #[error("verify error: {0}")]
    Verify(String),

    #[error("i/o error on `{path}`: {message}")]
    Io { path: String, message: String },
}

pub type Result<T> = std::result::Result<T, FormatError>;
