//! RogueFS block allocator: bitmap-based, stored in block 21.
//! Supports up to 4096 data blocks (1 bitmap block × 8 bits/byte × 512 bytes useful per block).

use super::superblock::{BITMAP_START, BLOCK_SIZE, DATA_START};

/// Number of data blocks tracked by the bitmap (4096 bits = 512 bytes).
pub const BITMAP_BITS: u32 = 4096;

/// In-memory bitmap cache (512 bytes = 4096 bits).
static mut BITMAP: [u8; 512] = [0u8; 512];
static mut BITMAP_LOADED: bool = false;

fn get_dev() -> Option<&'static dyn crate::drivers::traits::BlockDevice> {
    crate::drivers::nvme::get_block_device()
}

/// Load the bitmap from disk into the in-memory cache.
pub fn load_bitmap() -> bool {
    let dev = match get_dev() {
        Some(d) => d,
        None => return false,
    };
    let mut buf = [0u8; BLOCK_SIZE];
    if !dev.read_blocks((BITMAP_START as u64) * BLOCK_SIZE as u64, &mut buf) {
        return false;
    }
    unsafe {
        BITMAP[..512].copy_from_slice(&buf[..512]);
        BITMAP_LOADED = true;
    }
    true
}

/// Flush the in-memory bitmap to disk.
pub fn flush_bitmap() -> bool {
    let dev = match get_dev() {
        Some(d) => d,
        None => return false,
    };
    let mut buf = [0u8; BLOCK_SIZE];
    unsafe {
        buf[..512].copy_from_slice(&BITMAP[..512]);
    }
    dev.write_blocks((BITMAP_START as u64) * BLOCK_SIZE as u64, &buf)
}

/// Initialize bitmap to all-free (format time).
pub fn init_bitmap() -> bool {
    unsafe {
        for b in BITMAP.iter_mut() {
            *b = 0;
        }
        BITMAP_LOADED = true;
    }
    flush_bitmap()
}

/// Allocate one data block. Returns absolute block number (DATA_START + offset) or None.
pub fn alloc_block() -> Option<u32> {
    if unsafe { !BITMAP_LOADED } && !load_bitmap() {
        return None;
    }
    unsafe {
        for byte_idx in 0..512usize {
            let byte = BITMAP[byte_idx];
            if byte == 0xFF {
                continue;
            }
            // Find first zero bit
            for bit in 0..8u8 {
                if byte & (1 << bit) == 0 {
                    BITMAP[byte_idx] |= 1 << bit;
                    let data_offset = (byte_idx as u32) * 8 + (bit as u32);
                    if data_offset >= BITMAP_BITS {
                        return None;
                    }
                    let _ = flush_bitmap();
                    return Some(DATA_START + data_offset);
                }
            }
        }
    }
    None
}

/// Free a previously allocated block. `block` is an absolute block number.
pub fn free_block(block: u32) -> bool {
    if block < DATA_START {
        return false;
    }
    let data_offset = block - DATA_START;
    if data_offset >= BITMAP_BITS {
        return false;
    }
    if unsafe { !BITMAP_LOADED } && !load_bitmap() {
        return false;
    }
    let byte_idx = (data_offset / 8) as usize;
    let bit = (data_offset % 8) as u8;
    unsafe {
        BITMAP[byte_idx] &= !(1 << bit);
    }
    flush_bitmap()
}

/// Zero out a data block on disk (used when allocating fresh blocks).
pub fn zero_block(block: u32) -> bool {
    let dev = match get_dev() {
        Some(d) => d,
        None => return false,
    };
    let zero = [0u8; BLOCK_SIZE];
    dev.write_blocks((block as u64) * BLOCK_SIZE as u64, &zero)
}
