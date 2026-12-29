// ABI v1. Keep byte-for-byte identical in CoreFW and corefw-app-example.
#[repr(C)]
pub struct HostV1 {
    pub version: u16,
    pub size: u16,
    pub context: *mut u8,
    pub set: extern "aapcs" fn(u32, u32),
    pub op: extern "aapcs" fn(u32, u32, u32) -> u32,
    pub midi: unsafe extern "aapcs" fn(*mut u8, u32, *const u8, u32) -> u32,
}

pub type Entry = unsafe extern "aapcs" fn(*const HostV1, u32, u32) -> u32;
const _: () = assert!(core::mem::size_of::<HostV1>() == 20);
