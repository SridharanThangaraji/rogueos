//! RogueFS — capability-aware, journaled, crash-recoverable filesystem for RogueOS.
//!
//! Disk layout (blocks are 4096 bytes):
//!   Block 0:     Superblock
//!   Blocks 1-4:  Inode table (256 inodes, 64 bytes each)
//!   Blocks 5-20: Journal (16 blocks, 64 records each)
//!   Block 21:    Block bitmap (4096 data blocks tracked)
//!   Block 22+:   Data blocks

mod alloc;
mod dir;
pub mod inode;
pub mod journal;
pub mod ops;
pub mod superblock;

pub use ops::{
    close, close_fds_for_process, mkdir, open, read, seek, stat, unlink, write, FD_BASE,
    RogueStatBuf,
};

use superblock::{BLOCK_SIZE, DATA_START};

static mut ROOT_MOUNTED: bool = false;

/// Returns true if RogueFS is currently mounted.
pub fn root_mounted() -> bool {
    unsafe { ROOT_MOUNTED }
}

/// Attempt to mount RogueFS. Returns true on success.
/// Reads block 0, validates magic+checksum, replays journal.
pub fn mount() -> bool {
    let buf = match superblock::read_raw() {
        Some(b) => b,
        None => {
            crate::arch::serial::write_str("[RogueFS] mount: no block device\r\n");
            return false;
        }
    };
    if !superblock::validate(&buf) {
        crate::arch::serial::write_str("[RogueFS] mount: superblock invalid (magic or checksum)\r\n");
        return false;
    }
    crate::arch::serial::write_str("[RogueFS] mount: superblock valid\r\n");
    // Load bitmap
    if !alloc::load_bitmap() {
        crate::arch::serial::write_str("[RogueFS] mount: bitmap load failed\r\n");
        return false;
    }
    // Replay journal for crash recovery
    crate::arch::serial::write_str("[RogueFS] mount: replaying journal\r\n");
    journal::replay();
    crate::arch::serial::write_str("[RogueFS] mount: journal replayed\r\n");
    unsafe { ROOT_MOUNTED = true; }
    crate::arch::serial::write_str("[RogueFS] mount: mounted OK\r\n");
    true
}

/// Format the filesystem from scratch. Destroys all existing data.
/// Call only when no valid superblock is found (first boot).
pub fn format() {
    crate::arch::serial::write_str("[RogueFS] format: begin\r\n");
    // Estimate total blocks from a fixed default (2048 blocks = 8 MB)
    let total_blocks: u32 = 2048;

    // 1. Write superblock
    let mut sb_buf = [0u8; BLOCK_SIZE];
    superblock::init_fresh(&mut sb_buf, total_blocks);
    if !superblock::write_raw(&sb_buf) {
        crate::arch::serial::write_str("[RogueFS] format: superblock write failed\r\n");
        return;
    }
    crate::arch::serial::write_str("[RogueFS] format: superblock written\r\n");

    // 2. Zero inode table
    if !inode::init_inode_table() {
        crate::arch::serial::write_str("[RogueFS] format: inode table init failed\r\n");
        return;
    }
    crate::arch::serial::write_str("[RogueFS] format: inode table cleared\r\n");

    // 3. Clear journal
    if !journal::init_journal() {
        crate::arch::serial::write_str("[RogueFS] format: journal init failed\r\n");
        return;
    }
    crate::arch::serial::write_str("[RogueFS] format: journal cleared\r\n");

    // 4. Init bitmap (all free)
    if !alloc::init_bitmap() {
        crate::arch::serial::write_str("[RogueFS] format: bitmap init failed\r\n");
        return;
    }
    crate::arch::serial::write_str("[RogueFS] format: bitmap initialized\r\n");

    // 5. Allocate root directory data block (should be DATA_START = block 22)
    let root_data_blk = match alloc::alloc_block() {
        Some(b) => b,
        None => {
            crate::arch::serial::write_str("[RogueFS] format: failed to alloc root dir block\r\n");
            return;
        }
    };

    // 6. Create root dir inode (ino=1) with the allocated data block
    if !dir::init_root_dir(root_data_blk) {
        crate::arch::serial::write_str("[RogueFS] format: root dir init failed\r\n");
        return;
    }
    crate::arch::serial::write_str("[RogueFS] format: root dir created (ino=1 blk=");
    crate::arch::serial::write_hex(root_data_blk as u64);
    crate::arch::serial::write_str(")\r\n");
    crate::arch::serial::write_str("[RogueFS] format: complete\r\n");
}
