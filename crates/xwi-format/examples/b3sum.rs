use std::io::Read;

fn main() {
    for path in std::env::args().skip(1) {
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        let hash = blake3::hash(&bytes);
        println!(
            "BLAKE3 {}  ({} bytes)  {}",
            hash.to_hex(),
            bytes.len(),
            path
        );
    }
}
