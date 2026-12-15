use drover_common::install::EmbeddedAssets;

pub const DLL_X64: &[u8] = include_bytes!(env!("DROVER_DLL_X64_PATH"));
pub const DLL_X86: &[u8] = include_bytes!(env!("DROVER_DLL_X86_PATH"));
pub const PACKET_BIN: &[u8] = include_bytes!("../../../assets/drover-packet.bin");

pub fn embedded_assets() -> EmbeddedAssets<'static> {
    EmbeddedAssets {
        dll_x64: DLL_X64,
        dll_x86: DLL_X86,
        packet_bin: PACKET_BIN,
    }
}
