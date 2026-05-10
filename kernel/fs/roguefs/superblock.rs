//! RogueFS superblock: disk layout descriptor, magic, checksum, read/write/validate.

pub const MAGIC: u32 = 0x524F4746; // "ROGF"
pub const VERSION: u32 = 1;
pub const BLOCK_SIZE: usize = 4096;

pub const INODE_TABLE_START: u32 = 1;
pub const INODE_TABLE_BLOCKS: u32 = 4;
pub const JOURNAL_START: u32 = 5;
pub const JOURNAL_BLOCKS: u32 = 16;
pub const BITMAP_START: u32 = 21;
pub const BITMAP_BLOCKS: u32 = 1;
pub const DATA_START: u32 = 22;
pub const ROOT_INO: u32 = 1;

/// On-disk superblock. Occupies block 0. Must fit in 4096 bytes.
#[repr(C)]
pub struct Superblock {
    pub magic: u32,
    pub version: u32,
    pub block_size: u32,
    pub total_blocks: u32,
    pub inode_table_start: u32,
    pub inode_table_blocks: u32,
    pub journal_start: u32,
    pub journal_blocks: u32,
    pub bitmap_start: u32,
    pub bitmap_blocks: u32,
    pub data_start: u32,
    pub free_blocks: u32,
    pub free_inodes: u32,
    pub root_ino: u32,
    pub journal_seq: u64,
    pub checksum: u32,
    pub _pad: [u8; 4028], // 68 bytes of fields + 4028 pad = 4096 total
}

// 14 u32 fields = 56 bytes, + journal_seq(8) + checksum(4) = 68 bytes, + 4028 pad = 4096 bytes
const _: () = assert!(core::mem::size_of::<Superblock>() == 4096);

/// Compute XOR checksum of a superblock (all fields except the checksum itself).
fn compute_checksum(sb: &Superblock) -> u32 {
    let mut csum: u32 = 0;
    csum ^= sb.magic;
    csum ^= sb.version;
    csum ^= sb.block_size;
    csum ^= sb.total_blocks;
    csum ^= sb.inode_table_start;
    csum ^= sb.inode_table_blocks;
    csum ^= sb.journal_start;
    csum ^= sb.journal_blocks;
    csum ^= sb.bitmap_start;
    csum ^= sb.bitmap_blocks;
    csum ^= sb.data_start;
    csum ^= sb.free_blocks;
    csum ^= sb.free_inodes;
    csum ^= sb.root_ino;
    csum ^= (sb.journal_seq & 0xFFFF_FFFF) as u32;
    csum ^= (sb.journal_seq >> 32) as u32;
    csum
}

/// Read superblock from block 0 into a stack buffer and cast it.
/// Returns None if the device is unavailable.
pub fn read_raw() -> Option<[u8; BLOCK_SIZE]> {
    let dev = crate::drivers::nvme::get_block_device()?;
    let mut buf = [0u8; BLOCK_SIZE];
    if !dev.read_blocks(0, &mut buf) {
        return None;
    }
    Some(buf)
}

/// Write a block-sized buffer as the superblock (block 0).
pub fn write_raw(buf: &[u8; BLOCK_SIZE]) -> bool {
    match crate::drivers::nvme::get_block_device() {
        Some(dev) => dev.write_blocks(0, buf),
        None => false,
    }
}

/// Validate magic + checksum. Returns true if the superblock looks valid.
pub fn validate(buf: &[u8; BLOCK_SIZE]) -> bool {
    let sb = unsafe { &*(buf.as_ptr() as *const Superblock) };
    if sb.magic != MAGIC || sb.version != VERSION {
        return false;
    }
    let expected = compute_checksum(sb);
    sb.checksum == expected
}

/// Initialize a fresh superblock into the provided buffer. Sets checksum.
pub fn init_fresh(buf: &mut [u8; BLOCK_SIZE], total_blocks: u32) {
    // Zero the whole buffer first (covers _pad).
    for b in buf.iter_mut() {
        *b = 0;
    }
    let sb = unsafe { &mut *(buf.as_mut_ptr() as *mut Superblock) };
    sb.magic = MAGIC;
    sb.version = VERSION;
    sb.block_size = BLOCK_SIZE as u32;
    sb.total_blocks = total_blocks;
    sb.inode_table_start = INODE_TABLE_START;
    sb.inode_table_blocks = INODE_TABLE_BLOCKS;
    sb.journal_start = JOURNAL_START;
    sb.journal_blocks = JOURNAL_BLOCKS;
    sb.bitmap_start = BITMAP_START;
    sb.bitmap_blocks = BITMAP_BLOCKS;
    sb.data_start = DATA_START;
    sb.free_blocks = if total_blocks > DATA_START { total_blocks - DATA_START } else { 0 };
    sb.free_inodes = 255; // inode 0 reserved, root is ino 1
    sb.root_ino = ROOT_INO;
    sb.journal_seq = 0;
    sb.checksum = compute_checksum(sb);
}

/// Read current journal_seq from disk superblock without full validation.
pub fn read_journal_seq() -> u64 {
    match read_raw() {
        Some(buf) => {
            let sb = unsafe { &*(buf.as_ptr() as *const Superblock) };
            sb.journal_seq
        }
        None => 0,
    }
}

/// Increment and persist journal_seq in the on-disk superblock.
pub fn bump_journal_seq() -> u64 {
    let mut buf = match read_raw() {
        Some(b) => b,
        None => return 0,
    };
    let sb = unsafe { &mut *(buf.as_mut_ptr() as *mut Superblock) };
    sb.journal_seq += 1;
    let seq = sb.journal_seq;
    sb.checksum = compute_checksum(sb);
    let _ = write_raw(&buf);
    seq
}
