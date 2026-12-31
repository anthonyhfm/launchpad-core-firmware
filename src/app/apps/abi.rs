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

// Only packages declaring this capability may receive event 7. Older
// dispatchers treat unknown events as a fatal error.
pub const CAP_SYSEX: u8 = 1 << 4;
pub const EVENT_SYSEX: u32 = 7;
pub const REJECTED: u32 = 2;

// Event 7's argument points to this descriptor. Both the descriptor and
// its read-only payload live only until the entry function returns.
#[repr(C)]
pub struct SysEx {
    pub ptr: *const u8,
    pub len: u32,
}
