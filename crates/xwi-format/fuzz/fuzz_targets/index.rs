#![no_main]

use libfuzzer_sys::fuzz_target;
use xwi_format::index::{Footer, SliceHeader, decode_index, decode_index_slice};

fuzz_target!(|data: &[u8]| {
    if let Ok(entries) = decode_index(data) {
        let _ = xwi_format::index::validate_index(&entries);
    }
    let _ = decode_index_slice(data);
    let _ = Footer::decode(data);
    let _ = SliceHeader::decode(data);
});
