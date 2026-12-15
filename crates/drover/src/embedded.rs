use std::sync::OnceLock;

use drover_common::install::EmbeddedAssets;

const DLL_X64_DEFLATE: &[u8] = include_bytes!(env!("DROVER_DLL_X64_DEFLATE_PATH"));
const DLL_X86_DEFLATE: &[u8] = include_bytes!(env!("DROVER_DLL_X86_DEFLATE_PATH"));
const PACKET_BIN: &[u8] = include_bytes!("../../../assets/drover-packet.bin");

static DECOMPRESSED: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();

pub fn embedded_assets() -> EmbeddedAssets<'static> {
    let (x64, x86) = DECOMPRESSED.get_or_init(|| {
        let dll_x64 = miniz_oxide::inflate::decompress_to_vec(DLL_X64_DEFLATE)
            .expect("embedded x64 DLL deflate stream is valid");
        let dll_x86 = miniz_oxide::inflate::decompress_to_vec(DLL_X86_DEFLATE)
            .expect("embedded x86 DLL deflate stream is valid");
        (dll_x64, dll_x86)
    });

    EmbeddedAssets {
        dll_x64: x64.as_slice(),
        dll_x86: x86.as_slice(),
        packet_bin: PACKET_BIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_assets_decompress_cleanly() {
        let assets = embedded_assets();
        assert!(!assets.dll_x64.is_empty());
        assert!(!assets.dll_x86.is_empty());
        assert!(!assets.packet_bin.is_empty());
    }
}
