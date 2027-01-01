#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(data) = xwi_format::dat::UninstallData::decode(data) {
        if data.validate().is_ok() {
            let _ = data.encode();
        }
    }
});
