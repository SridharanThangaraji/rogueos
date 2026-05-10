//! RogueFS directory support: DirEntry, find/add/remove entries in a directory inode.

use super::superblock::BLOCK_SIZE;
use super::inode::{read_inode_validated, write_inode, Inode, KIND_DIR};

/// 32-byte directory entry: 4-byte ino + 28-byte name (null-padded).
/// 128 entries fit in a 4096-byte data block.
#[repr(C)]
pub struct DirEntry {
    pub ino: u32,        // 0 = unused slot
    pub name: [u8; 28], // up to 27 chars + null terminator
}

const _: () = assert!(core::mem::size_of::<DirEntry>() == 32);

const ENTRIES_PER_BLOCK: usize = BLOCK_SIZE / 32; // 128

fn get_dev() -> Option<&'static dyn crate::drivers::traits::BlockDevice> {
    crate::drivers::nvme::get_block_device()
}

/// Read a data block at absolute block number `blk`.
fn read_data_block(blk: u32, buf: &mut [u8; BLOCK_SIZE]) -> bool {
    match get_dev() {
        Some(dev) => dev.read_blocks((blk as u64) * BLOCK_SIZE as u64, buf),
        None => false,
    }
}

/// Write a data block at absolute block number `blk`.
fn write_data_block(blk: u32, buf: &[u8; BLOCK_SIZE]) -> bool {
    match get_dev() {
        Some(dev) => dev.write_blocks((blk as u64) * BLOCK_SIZE as u64, buf),
        None => false,
    }
}

/// Compare a DirEntry name against a byte slice. Returns true if they match.
fn name_matches(entry_name: &[u8; 28], name: &[u8]) -> bool {
    let name_len = name.len().min(27);
    for i in 0..name_len {
        if entry_name[i] != name[i] {
            return false;
        }
    }
    // Entry must end at name_len (either null or same length)
    if name_len < 28 && entry_name[name_len] != 0 && name_len == name.len() {
        return false;
    }
    true
}

/// Find a name in a directory inode. Returns (ino, block_idx, slot_idx) or None.
pub fn find_in_dir(dir_ino: u32, name: &[u8]) -> Option<(u32, usize, usize)> {
    if name.is_empty() || name.len() > 27 {
        return None;
    }
    let raw = read_inode_validated(dir_ino)?;
    let dir = unsafe { &*(raw.as_ptr() as *const Inode) };
    if dir.kind != KIND_DIR {
        return None;
    }

    for (bi, &blk) in dir.blocks.iter().enumerate() {
        if blk == 0 {
            continue;
        }
        let mut buf = [0u8; BLOCK_SIZE];
        if !read_data_block(blk, &mut buf) {
            continue;
        }
        for slot in 0..ENTRIES_PER_BLOCK {
            let off = slot * 32;
            let entry = unsafe { &*(buf[off..].as_ptr() as *const DirEntry) };
            if entry.ino == 0 {
                continue;
            }
            if name_matches(&entry.name, name) {
                return Some((entry.ino, bi, slot));
            }
        }
    }
    None
}

/// Add a (name -> ino) entry to directory `dir_ino`.
/// Finds the first free slot in existing blocks, or fails if no space.
/// Returns true on success.
pub fn add_to_dir(dir_ino: u32, name: &[u8], child_ino: u32) -> bool {
    if name.is_empty() || name.len() > 27 || child_ino == 0 {
        return false;
    }
    let raw = match read_inode_validated(dir_ino) {
        Some(r) => r,
        None => return false,
    };
    let dir = unsafe { &*(raw.as_ptr() as *const Inode) };
    if dir.kind != KIND_DIR {
        return false;
    }

    for &blk in &dir.blocks {
        if blk == 0 {
            continue;
        }
        let mut buf = [0u8; BLOCK_SIZE];
        if !read_data_block(blk, &mut buf) {
            continue;
        }
        for slot in 0..ENTRIES_PER_BLOCK {
            let off = slot * 32;
            let entry = unsafe { &mut *(buf[off..].as_mut_ptr() as *mut DirEntry) };
            if entry.ino == 0 {
                // Free slot — write here
                entry.ino = child_ino;
                entry.name = [0u8; 28];
                let copy_len = name.len().min(27);
                entry.name[..copy_len].copy_from_slice(&name[..copy_len]);
                return write_data_block(blk, &buf);
            }
        }
    }
    false
}

/// Remove a name from directory `dir_ino` (zero the ino field).
/// Returns true if found and removed.
pub fn remove_from_dir(dir_ino: u32, name: &[u8]) -> bool {
    if name.is_empty() || name.len() > 27 {
        return false;
    }
    let raw = match read_inode_validated(dir_ino) {
        Some(r) => r,
        None => return false,
    };
    let dir = unsafe { &*(raw.as_ptr() as *const Inode) };
    if dir.kind != KIND_DIR {
        return false;
    }

    for &blk in &dir.blocks {
        if blk == 0 {
            continue;
        }
        let mut buf = [0u8; BLOCK_SIZE];
        if !read_data_block(blk, &mut buf) {
            continue;
        }
        for slot in 0..ENTRIES_PER_BLOCK {
            let off = slot * 32;
            let entry = unsafe { &mut *(buf[off..].as_mut_ptr() as *mut DirEntry) };
            if entry.ino == 0 {
                continue;
            }
            if name_matches(&entry.name, name) {
                entry.ino = 0;
                entry.name = [0u8; 28];
                return write_data_block(blk, &buf);
            }
        }
    }
    false
}

/// Create the root directory inode (ino=1) and one empty data block.
/// Called at format time.
pub fn init_root_dir(dir_data_block: u32) -> bool {
    use super::inode::{compute_checksum, KIND_DIR};
    // Zero out the data block
    let zero = [0u8; BLOCK_SIZE];
    if !write_data_block(dir_data_block, &zero) {
        return false;
    }
    // Create root inode
    let mut raw = [0u8; 64];
    {
        let inode = unsafe { &mut *(raw.as_mut_ptr() as *mut Inode) };
        inode.ino = 1;
        inode.kind = KIND_DIR;
        inode.size = BLOCK_SIZE as u32;
        inode.blocks[0] = dir_data_block;
        inode.cap_read = 0;
        inode.cap_write = 0;
        inode.link_count = 1;
        inode.checksum = compute_checksum(inode);
    }
    super::inode::write_inode_raw(1, &raw)
}

/// List all entries in directory `dir_ino`. Writes name\n to buf. Returns bytes written.
pub fn list_dir(dir_ino: u32, buf: &mut [u8]) -> usize {
    let raw = match read_inode_validated(dir_ino) {
        Some(r) => r,
        None => return 0,
    };
    let dir = unsafe { &*(raw.as_ptr() as *const Inode) };
    if dir.kind != KIND_DIR {
        return 0;
    }
    let mut written = 0;
    for &blk in &dir.blocks {
        if blk == 0 {
            continue;
        }
        let mut blk_buf = [0u8; BLOCK_SIZE];
        if !read_data_block(blk, &mut blk_buf) {
            continue;
        }
        for slot in 0..ENTRIES_PER_BLOCK {
            let off = slot * 32;
            let entry = unsafe { &*(blk_buf[off..].as_ptr() as *const DirEntry) };
            if entry.ino == 0 {
                continue;
            }
            let name_len = (0..27).take_while(|&k| entry.name[k] != 0).count();
            if name_len == 0 {
                continue;
            }
            if written + name_len + 1 > buf.len() {
                return written;
            }
            buf[written..written + name_len].copy_from_slice(&entry.name[..name_len]);
            buf[written + name_len] = b'\n';
            written += name_len + 1;
        }
    }
    written
}
