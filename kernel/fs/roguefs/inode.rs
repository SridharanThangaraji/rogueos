//! RogueFS inode: 64-byte on-disk structure, read/write/alloc/free.

use super::superblock::{BLOCK_SIZE, INODE_TABLE_START};

/// Maximum inodes: 4 blocks × 64 inodes/block = 256, inode 0 is reserved.
pub const MAX_INODES: u32 = 256;
/// Inodes per 4096-byte block (64 bytes each).
pub const INODES_PER_BLOCK: u32 = 64;

pub const KIND_FREE: u8 = 0;
pub const KIND_FILE: u8 = 1;
pub const KIND_DIR: u8 = 2;

/// Maximum file size: 4 direct block pointers × 4096 = 16 KB.
pub const MAX_DIRECT_BLOCKS: usize = 4;

/// 64-byte on-disk inode.
///
/// Layout:
///   ino(4) kind(1) _pad(3) size(4) blocks[4](16)
///   cap_read(4) cap_write(4) iflow_secrecy(4) iflow_integrity(4)
///   created(4) modified(4) link_count(2) _pad2(2) checksum(4)
///   _pad3(4)
/// Total: 4+1+3+4+16+4+4+4+4+4+4+2+2+4+4 = 64 bytes
#[repr(C)]
pub struct Inode {
    pub ino: u32,              // 4
    pub kind: u8,              // 1
    pub _pad: [u8; 3],         // 3
    pub size: u32,             // 4
    pub blocks: [u32; 4],      // 16
    pub cap_read: u32,         // 4
    pub cap_write: u32,        // 4
    pub iflow_secrecy: u32,    // 4
    pub iflow_integrity: u32,  // 4
    pub created: u32,          // 4
    pub modified: u32,         // 4
    pub link_count: u16,       // 2
    pub _pad2: [u8; 2],        // 2
    pub checksum: u32,         // 4
    pub _pad3: u32,            // 4
}  // 4+1+3+4+16+4+4+4+4+4+4+2+2+4+4 = 64 bytes

const _: () = assert!(core::mem::size_of::<Inode>() == 64);

/// Compute XOR checksum over all inode fields except `checksum` itself.
pub fn compute_checksum(inode: &Inode) -> u32 {
    let mut c: u32 = 0;
    c ^= inode.ino;
    c ^= inode.kind as u32;
    c ^= inode.size;
    for &b in &inode.blocks {
        c ^= b;
    }
    c ^= inode.cap_read;
    c ^= inode.cap_write;
    c ^= inode.iflow_secrecy;
    c ^= inode.iflow_integrity;
    c ^= inode.created;
    c ^= inode.modified;
    c ^= inode.link_count as u32;
    c
}

fn block_for_ino(ino: u32) -> u32 {
    INODE_TABLE_START + ino / INODES_PER_BLOCK
}

fn offset_in_block(ino: u32) -> usize {
    ((ino % INODES_PER_BLOCK) as usize) * 64
}

fn get_dev() -> Option<&'static dyn crate::drivers::traits::BlockDevice> {
    crate::drivers::nvme::get_block_device()
}

/// Read inode `ino` from disk. Returns a stack copy of the 64-byte inode data.
/// Returns None if ino is out of range, device unavailable, or inode is free.
pub fn read_inode(ino: u32) -> Option<[u8; 64]> {
    if ino == 0 || ino >= MAX_INODES {
        return None;
    }
    let dev = get_dev()?;
    let blk = block_for_ino(ino);
    let off = offset_in_block(ino);
    let mut buf = [0u8; BLOCK_SIZE];
    if !dev.read_blocks((blk as u64) * BLOCK_SIZE as u64, &mut buf) {
        return None;
    }
    let mut out = [0u8; 64];
    out.copy_from_slice(&buf[off..off + 64]);
    Some(out)
}

/// Read and validate inode `ino`. Returns validated inode bytes or None.
pub fn read_inode_validated(ino: u32) -> Option<[u8; 64]> {
    let raw = read_inode(ino)?;
    let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
    if inode.kind == KIND_FREE {
        return None;
    }
    let expected = compute_checksum(inode);
    if inode.checksum != expected {
        return None;
    }
    Some(raw)
}

/// Write a 64-byte inode buffer to disk at the correct location for `ino`.
pub fn write_inode_raw(ino: u32, raw: &[u8; 64]) -> bool {
    if ino == 0 || ino >= MAX_INODES {
        return false;
    }
    let dev = match get_dev() {
        Some(d) => d,
        None => return false,
    };
    let blk = block_for_ino(ino);
    let off = offset_in_block(ino);
    let byte_off = (blk as u64) * BLOCK_SIZE as u64;
    let mut buf = [0u8; BLOCK_SIZE];
    if !dev.read_blocks(byte_off, &mut buf) {
        return false;
    }
    buf[off..off + 64].copy_from_slice(raw);
    dev.write_blocks(byte_off, &buf)
}

/// Write an `Inode` to disk, computing checksum first.
pub fn write_inode(inode: &mut Inode) -> bool {
    inode.checksum = compute_checksum(inode);
    let raw = unsafe {
        core::slice::from_raw_parts(inode as *const Inode as *const u8, 64)
    };
    let mut buf64 = [0u8; 64];
    buf64.copy_from_slice(raw);
    write_inode_raw(inode.ino, &buf64)
}

/// Allocate a free inode (kind != 0, ino >= 2 for non-root). Returns ino or None.
/// Inode 1 is reserved for root directory (pre-allocated at format time).
pub fn alloc_inode(start_from: u32) -> Option<u32> {
    for ino in start_from..MAX_INODES {
        if let Some(raw) = read_inode(ino) {
            let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
            if inode.kind == KIND_FREE && inode.ino == 0 {
                return Some(ino);
            }
        }
    }
    None
}

/// Mark inode `ino` as free (zero it out on disk).
pub fn free_inode(ino: u32) -> bool {
    if ino == 0 || ino == 1 || ino >= MAX_INODES {
        return false;
    }
    let raw = [0u8; 64];
    write_inode_raw(ino, &raw)
}

/// Zero out the entire inode table (format time).
pub fn init_inode_table() -> bool {
    let dev = match get_dev() {
        Some(d) => d,
        None => return false,
    };
    let zero = [0u8; BLOCK_SIZE];
    for i in 0..super::superblock::INODE_TABLE_BLOCKS {
        let blk = INODE_TABLE_START + i;
        if !dev.write_blocks((blk as u64) * BLOCK_SIZE as u64, &zero) {
            return false;
        }
    }
    true
}
