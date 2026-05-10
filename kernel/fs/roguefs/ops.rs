//! RogueFS operations: open/close/read/write/stat/unlink/mkdir and open-file table.

use super::inode::{
    alloc_inode, compute_checksum, free_inode, read_inode_validated, write_inode, write_inode_raw,
    Inode, KIND_DIR, KIND_FILE, MAX_INODES,
};
use super::dir::{add_to_dir, find_in_dir, remove_from_dir};
use super::alloc::{alloc_block, free_block, zero_block};
use super::journal::{append_record, clear_record, JournalOp, JournalRecord};
use super::superblock::{BLOCK_SIZE, ROOT_INO};

use libs::cap;

/// Maximum simultaneously open files in RogueFS.
const MAX_ROGUE_FDS: usize = 8;
/// RogueFS fds start at 100 to avoid conflict with SimpleFS fds (3-10).
pub const FD_BASE: u32 = 100;

#[derive(Clone, Copy)]
struct RogueFdEntry {
    ino: u32,       // 0 = unused
    offset: u32,
    owner_pid: u32, // 0 = no owner
    flags: u32,
}

static mut ROGUE_FD_TABLE: [RogueFdEntry; MAX_ROGUE_FDS] = [RogueFdEntry {
    ino: 0,
    offset: 0,
    owner_pid: 0,
    flags: 0,
}; MAX_ROGUE_FDS];

/// Stat buffer returned by stat().
pub struct RogueStatBuf {
    pub ino: u32,
    pub kind: u8,
    pub size: u32,
    pub cap_read: u32,
    pub cap_write: u32,
    pub created: u32,
    pub modified: u32,
}

fn fd_to_slot(fd: u32) -> Option<usize> {
    if fd < FD_BASE || fd >= FD_BASE + MAX_ROGUE_FDS as u32 {
        return None;
    }
    Some((fd - FD_BASE) as usize)
}

fn get_dev() -> Option<&'static dyn crate::drivers::traits::BlockDevice> {
    crate::drivers::nvme::get_block_device()
}

pub use crate::fs::vfs::OpenFlags;

/// Open a file by name (flat namespace on root dir). Returns fd (>=FD_BASE) or None.
pub fn open(path: &[u8], flags: u32, owner_pid: u32, caller_caps: u64) -> Option<u32> {
    if path.is_empty() || path.len() > 27 {
        return None;
    }
    // Find free fd slot
    let slot = unsafe {
        (0..MAX_ROGUE_FDS).find(|&i| ROGUE_FD_TABLE[i].ino == 0)?
    };

    let is_write = (flags & (OpenFlags::O_WRONLY | OpenFlags::O_RDWR)) != 0;
    let is_read  = (flags & OpenFlags::O_RDWR) != 0 || flags == OpenFlags::O_RDONLY;
    let is_creat = (flags & OpenFlags::O_CREAT) != 0;

    match find_in_dir(ROOT_INO, path) {
        Some((ino, _, _)) => {
            // File exists — validate caps
            let raw = read_inode_validated(ino)?;
            let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
            if inode.kind != KIND_FILE {
                return None;
            }
            // Check read capability
            if is_read && inode.cap_read != 0 && (caller_caps & inode.cap_read as u64) == 0 {
                crate::arch::serial::write_str("[RogueFS] open: read cap denied ino=");
                crate::arch::serial::write_hex(ino as u64);
                crate::arch::serial::write_str("\r\n");
                return None;
            }
            // Check write capability
            if is_write && inode.cap_write != 0 && (caller_caps & inode.cap_write as u64) == 0 {
                crate::arch::serial::write_str("[RogueFS] open: write cap denied ino=");
                crate::arch::serial::write_hex(ino as u64);
                crate::arch::serial::write_str("\r\n");
                return None;
            }
            // Check IFC: file secrecy vs current process label
            if is_read && inode.iflow_secrecy != 0 {
                let cur_label = crate::iflow::current_label();
                if (inode.iflow_secrecy as u64 & !cur_label.secrecy) != 0 {
                    crate::arch::serial::write_str("[RogueFS] open: IFC secrecy denied ino=");
                    crate::arch::serial::write_hex(ino as u64);
                    crate::arch::serial::write_str("\r\n");
                    return None;
                }
            }
            // O_TRUNC: zero the file
            if (flags & OpenFlags::O_TRUNC) != 0 && is_write {
                trunc_inode(ino);
            }
            let offset = 0u32;
            unsafe {
                ROGUE_FD_TABLE[slot].ino = ino;
                ROGUE_FD_TABLE[slot].offset = offset;
                ROGUE_FD_TABLE[slot].owner_pid = owner_pid;
                ROGUE_FD_TABLE[slot].flags = flags;
            }
            Some(FD_BASE + slot as u32)
        }
        None if is_creat => {
            // Create new file
            // Need write cap at root level — for now any caller with FS_WRITE can create
            if (caller_caps & cap::FS_WRITE) == 0 {
                crate::arch::serial::write_str("[RogueFS] open: create denied, no FS_WRITE cap\r\n");
                return None;
            }
            let ino = alloc_inode(2)?;
            let now = current_ticks();
            let mut raw = [0u8; 64];
            {
                let inode = unsafe { &mut *(raw.as_mut_ptr() as *mut Inode) };
                inode.ino = ino;
                inode.kind = KIND_FILE;
                inode.size = 0;
                inode.cap_read = 0;
                inode.cap_write = cap::FS_WRITE as u32;
                inode.created = now;
                inode.modified = now;
                inode.link_count = 1;
                inode.checksum = compute_checksum(inode);
            }
            // Journal the create
            let mut jrec = JournalRecord {
                seq: super::superblock::bump_journal_seq() as u32,
                op: JournalOp::InodeCreate as u8,
                _pad: [0; 3],
                ino,
                block: 0,
                old_data: [0; 24],
                new_data: [0; 16],
                checksum: 0,
                _pad2: 0,
            };
            jrec.new_data[..4].copy_from_slice(&ino.to_le_bytes());
            jrec.new_data[4] = KIND_FILE;
            let jidx = append_record(&mut jrec);

            // Write inode
            if !write_inode_raw(ino, &raw) {
                return None;
            }
            // Add to root directory
            if !add_to_dir(ROOT_INO, path, ino) {
                let _ = free_inode(ino);
                return None;
            }
            // Clear journal record
            if let Some(idx) = jidx {
                let _ = clear_record(idx);
            }
            crate::arch::serial::write_str("[RogueFS] created ino=");
            crate::arch::serial::write_hex(ino as u64);
            crate::arch::serial::write_str("\r\n");
            unsafe {
                ROGUE_FD_TABLE[slot].ino = ino;
                ROGUE_FD_TABLE[slot].offset = 0;
                ROGUE_FD_TABLE[slot].owner_pid = owner_pid;
                ROGUE_FD_TABLE[slot].flags = flags;
            }
            Some(FD_BASE + slot as u32)
        }
        None => None,
    }
}

/// Close a RogueFS fd.
pub fn close(fd: u32) -> bool {
    let slot = match fd_to_slot(fd) {
        Some(s) => s,
        None => return false,
    };
    unsafe {
        if ROGUE_FD_TABLE[slot].ino == 0 {
            return false;
        }
        ROGUE_FD_TABLE[slot].ino = 0;
        ROGUE_FD_TABLE[slot].owner_pid = 0;
        true
    }
}

/// Close all fds owned by `pid`.
pub fn close_fds_for_process(pid: u32) {
    if pid == 0 {
        return;
    }
    unsafe {
        for i in 0..MAX_ROGUE_FDS {
            if ROGUE_FD_TABLE[i].owner_pid == pid {
                ROGUE_FD_TABLE[i].ino = 0;
                ROGUE_FD_TABLE[i].owner_pid = 0;
            }
        }
    }
}

/// Read from an open RogueFS fd. Returns bytes read.
pub fn read(fd: u32, buf: &mut [u8]) -> usize {
    let slot = match fd_to_slot(fd) {
        Some(s) => s,
        None => return 0,
    };
    let (ino, offset) = unsafe {
        let e = &ROGUE_FD_TABLE[slot];
        if e.ino == 0 { return 0; }
        (e.ino, e.offset)
    };
    let n = read_at(ino, offset, buf);
    unsafe {
        ROGUE_FD_TABLE[slot].offset = offset + n as u32;
    }
    n
}

/// Write to an open RogueFS fd. Returns bytes written.
pub fn write(fd: u32, data: &[u8]) -> usize {
    let slot = match fd_to_slot(fd) {
        Some(s) => s,
        None => return 0,
    };
    let (ino, offset) = unsafe {
        let e = &ROGUE_FD_TABLE[slot];
        if e.ino == 0 { return 0; }
        (e.ino, e.offset)
    };
    let n = write_at(ino, offset, data);
    unsafe {
        ROGUE_FD_TABLE[slot].offset = offset + n as u32;
    }
    n
}

/// Seek on a RogueFS fd.
pub fn seek(fd: u32, offset: i64, whence: u32) -> Option<u32> {
    let slot = fd_to_slot(fd)?;
    let (ino, cur) = unsafe {
        let e = &ROGUE_FD_TABLE[slot];
        if e.ino == 0 { return None; }
        (e.ino, e.offset)
    };
    let raw = read_inode_validated(ino)?;
    let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
    let size = inode.size;
    let new_off: u32 = match whence {
        0 => offset.max(0) as u32,               // SEEK_SET
        1 => (cur as i64 + offset).max(0) as u32, // SEEK_CUR
        2 => (size as i64 + offset).max(0) as u32, // SEEK_END
        _ => return None,
    };
    unsafe {
        ROGUE_FD_TABLE[slot].offset = new_off;
    }
    Some(new_off)
}

/// Stat a file by name. Returns RogueStatBuf or None.
pub fn stat(path: &[u8]) -> Option<RogueStatBuf> {
    let (ino, _, _) = find_in_dir(ROOT_INO, path)?;
    let raw = read_inode_validated(ino)?;
    let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
    Some(RogueStatBuf {
        ino,
        kind: inode.kind,
        size: inode.size,
        cap_read: inode.cap_read,
        cap_write: inode.cap_write,
        created: inode.created,
        modified: inode.modified,
    })
}

/// Unlink (delete) a file by name. Requires caller to have write caps.
pub fn unlink(path: &[u8], caller_caps: u64) -> bool {
    let (ino, _, _) = match find_in_dir(ROOT_INO, path) {
        Some(x) => x,
        None => return false,
    };
    let raw = match read_inode_validated(ino) {
        Some(r) => r,
        None => return false,
    };
    let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
    if inode.cap_write != 0 && (caller_caps & inode.cap_write as u64) == 0 {
        crate::arch::serial::write_str("[RogueFS] unlink: cap denied ino=");
        crate::arch::serial::write_hex(ino as u64);
        crate::arch::serial::write_str("\r\n");
        return false;
    }
    // Journal the delete
    let mut jrec = JournalRecord {
        seq: super::superblock::bump_journal_seq() as u32,
        op: JournalOp::InodeDelete as u8,
        _pad: [0; 3],
        ino,
        block: 0,
        old_data: [0; 24],
        new_data: [0; 16],
        checksum: 0,
        _pad2: 0,
    };
    let jidx = append_record(&mut jrec);
    // Free all data blocks
    for &blk in &inode.blocks {
        if blk != 0 {
            let _ = free_block(blk);
        }
    }
    // Remove from directory
    let _ = remove_from_dir(ROOT_INO, path);
    // Free inode
    let _ = free_inode(ino);
    // Clear journal
    if let Some(idx) = jidx {
        let _ = clear_record(idx);
    }
    true
}

/// Create a directory in the root dir.
pub fn mkdir(name: &[u8], cap_read: u32, cap_write: u32) -> bool {
    if name.is_empty() || name.len() > 27 {
        return false;
    }
    if find_in_dir(ROOT_INO, name).is_some() {
        return false; // already exists
    }
    let ino = match alloc_inode(2) {
        Some(i) => i,
        None => return false,
    };
    let data_blk = match alloc_block() {
        Some(b) => b,
        None => return false,
    };
    let _ = zero_block(data_blk);
    let now = current_ticks();
    let mut raw = [0u8; 64];
    {
        let inode = unsafe { &mut *(raw.as_mut_ptr() as *mut Inode) };
        inode.ino = ino;
        inode.kind = KIND_DIR;
        inode.size = BLOCK_SIZE as u32;
        inode.blocks[0] = data_blk;
        inode.cap_read = cap_read;
        inode.cap_write = cap_write;
        inode.created = now;
        inode.modified = now;
        inode.link_count = 1;
        inode.checksum = compute_checksum(inode);
    }
    if !write_inode_raw(ino, &raw) {
        return false;
    }
    if !add_to_dir(ROOT_INO, name, ino) {
        let _ = free_inode(ino);
        let _ = free_block(data_blk);
        return false;
    }
    true
}

// ──────────────────────────────────────────────────────────────────────────────
// Internal helpers
// ──────────────────────────────────────────────────────────────────────────────

/// Read file data at byte offset from inode `ino`. Returns bytes read.
fn read_at(ino: u32, offset: u32, buf: &mut [u8]) -> usize {
    if buf.is_empty() {
        return 0;
    }
    let raw = match read_inode_validated(ino) {
        Some(r) => r,
        None => return 0,
    };
    let inode = unsafe { &*(raw.as_ptr() as *const Inode) };
    if offset >= inode.size {
        return 0;
    }
    let to_read = ((inode.size - offset) as usize).min(buf.len());
    let dev = match get_dev() {
        Some(d) => d,
        None => return 0,
    };
    let mut read = 0;
    let mut cur_off = offset as usize;
    while read < to_read {
        let blk_idx = cur_off / BLOCK_SIZE;
        if blk_idx >= 4 {
            break;
        }
        let blk = inode.blocks[blk_idx];
        if blk == 0 {
            break;
        }
        let in_block = cur_off % BLOCK_SIZE;
        let mut blk_buf = [0u8; BLOCK_SIZE];
        if !dev.read_blocks((blk as u64) * BLOCK_SIZE as u64, &mut blk_buf) {
            break;
        }
        let copy = (BLOCK_SIZE - in_block).min(to_read - read);
        buf[read..read + copy].copy_from_slice(&blk_buf[in_block..in_block + copy]);
        read += copy;
        cur_off += copy;
    }
    read
}

/// Write file data at byte offset to inode `ino`. Returns bytes written.
fn write_at(ino: u32, offset: u32, data: &[u8]) -> usize {
    if data.is_empty() {
        return 0;
    }
    let raw = match read_inode_validated(ino) {
        Some(r) => r,
        None => return 0,
    };
    let inode_old = unsafe { &*(raw.as_ptr() as *const Inode) };
    if inode_old.kind != KIND_FILE {
        return 0;
    }

    // Check bounds: max 4 blocks × 4096 = 16KB
    let end = offset as usize + data.len();
    if end > 4 * BLOCK_SIZE {
        return 0;
    }

    // Clone inode for mutation
    let mut inode_raw = raw;
    let inode = unsafe { &mut *(inode_raw.as_mut_ptr() as *mut Inode) };

    let dev = match get_dev() {
        Some(d) => d,
        None => return 0,
    };

    // Journal the write (before mutation)
    let mut jrec = JournalRecord {
        seq: super::superblock::bump_journal_seq() as u32,
        op: JournalOp::InodeUpdate as u8,
        _pad: [0; 3],
        ino,
        block: 0,
        old_data: [0; 24],
        new_data: [0; 16],
        checksum: 0,
        _pad2: 0,
    };
    // Store old ino/size in old_data
    jrec.old_data[..4].copy_from_slice(&ino.to_le_bytes());
    jrec.old_data[4..8].copy_from_slice(&inode.size.to_le_bytes());
    let jidx = append_record(&mut jrec);

    let mut written = 0;
    let mut cur_off = offset as usize;
    while written < data.len() {
        let blk_idx = cur_off / BLOCK_SIZE;
        if blk_idx >= 4 {
            break;
        }
        // Allocate block if not present
        if inode.blocks[blk_idx] == 0 {
            let new_blk = match alloc_block() {
                Some(b) => b,
                None => break,
            };
            let _ = zero_block(new_blk);
            inode.blocks[blk_idx] = new_blk;
        }
        let blk = inode.blocks[blk_idx];
        let in_block = cur_off % BLOCK_SIZE;
        let mut blk_buf = [0u8; BLOCK_SIZE];
        let _ = dev.read_blocks((blk as u64) * BLOCK_SIZE as u64, &mut blk_buf);
        let copy = (BLOCK_SIZE - in_block).min(data.len() - written);
        blk_buf[in_block..in_block + copy].copy_from_slice(&data[written..written + copy]);
        if !dev.write_blocks((blk as u64) * BLOCK_SIZE as u64, &blk_buf) {
            break;
        }
        written += copy;
        cur_off += copy;
    }

    // Update inode size and modified timestamp
    let new_end = offset as u32 + written as u32;
    if new_end > inode.size {
        inode.size = new_end;
    }
    inode.modified = current_ticks();
    inode.checksum = compute_checksum(inode);
    let _ = write_inode_raw(ino, &inode_raw);

    // Clear journal record
    if let Some(idx) = jidx {
        let _ = clear_record(idx);
    }
    written
}

/// Truncate a file (zero its size and free blocks).
fn trunc_inode(ino: u32) {
    let raw = match read_inode_validated(ino) {
        Some(r) => r,
        None => return,
    };
    let mut inode_raw = raw;
    let inode = unsafe { &mut *(inode_raw.as_mut_ptr() as *mut Inode) };
    for blk in inode.blocks.iter_mut() {
        if *blk != 0 {
            let _ = free_block(*blk);
            *blk = 0;
        }
    }
    inode.size = 0;
    inode.modified = current_ticks();
    inode.checksum = compute_checksum(inode);
    let _ = write_inode_raw(ino, &inode_raw);
}

/// Get a monotonic tick counter (truncated to u32) via RDTSC.
fn current_ticks() -> u32 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let lo: u32;
        core::arch::asm!("rdtsc", out("eax") lo, out("edx") _, options(nostack, nomem, preserves_flags));
        lo
    }
    #[cfg(not(target_arch = "x86_64"))]
    0u32
}
