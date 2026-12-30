use std::sync::OnceLock;

use drover_common::install::{ArchAssets, EmbeddedAssets};

const DLL_X64: &[u8] = include_bytes!(env!("DROVER_DLL_X64_DEFLATE_PATH"));
const DLL_X86: &[u8] = include_bytes!(env!("DROVER_DLL_X86_DEFLATE_PATH"));
const LAUNCHER_X64: &[u8] = include_bytes!(env!("DROVER_LAUNCHER_X64_DEFLATE_PATH"));
const LAUNCHER_X86: &[u8] = include_bytes!(env!("DROVER_LAUNCHER_X86_DEFLATE_PATH"));
const PACKET_BIN: &[u8] = include_bytes!("../../../assets/drover-packet.bin");

static UNPACKED: OnceLock<[Vec<u8>; 4]> = OnceLock::new();

pub fn embedded_assets() -> EmbeddedAssets<'static> {
    let [dll_x64, dll_x86, launcher_x64, launcher_x86] = UNPACKED.get_or_init(|| {
        [DLL_X64, DLL_X86, LAUNCHER_X64, LAUNCHER_X86].map(|packed| {
            miniz_oxide::inflate::decompress_to_vec(packed)
                .expect("embedded deflate stream is valid")
        })
    });
    EmbeddedAssets {
        x64: ArchAssets { dll: dll_x64, launcher: launcher_x64 },
        x86: ArchAssets { dll: dll_x86, launcher: launcher_x86 },
        packet_bin: PACKET_BIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_assets_decompress_cleanly() {
        let assets = embedded_assets();
        for arch in [assets.x64, assets.x86] {
            assert!(!arch.dll.is_empty());
            assert!(!arch.launcher.is_empty());
        }
        assert!(!assets.packet_bin.is_empty());
    }
}
