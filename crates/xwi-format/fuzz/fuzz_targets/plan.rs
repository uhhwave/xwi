#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(decoded) = xwi_format::plan::Plan::decode(data) {
        if decoded.plan.validate().is_ok() {
            let encoded = decoded.plan.encode();
            let _ = xwi_format::plan::Plan::decode(&encoded);
        }
    }
});
