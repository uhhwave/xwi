#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(resources) = xwi_format::pe::read_pe_resources(data) {
        let _ = resources.is_uninstaller_mode();
        if let Some(blob) = resources.plan_blob() {
            let _ = xwi_format::plan::Plan::decode(blob);
        }
    }
});
