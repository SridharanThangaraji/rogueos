//! Threads: same-address-space execution units.
//!
//! A thread shares CR3 (address space) and IFlow label with its creator,
//! but has its own kernel stack, TrapFrame, and scheduler slot.
//! Threads are represented as ProcessDescriptor entries with `thread_group`
//! set to the parent pid, and share the parent's CR3.

use crate::arch::x86_64::gdt;
use crate::process::{
    lifecycle,
    pid,
    process::{ProcessDescriptor, ProcessState, TrapFrame, MAX_PROCESSES},
    scheduler,
};

/// Per-thread argument passed in rdi when the thread entry is called.
/// Stored here since TrapFrame does not include general-purpose registers.
static mut THREAD_ARGS: [u64; MAX_PROCESSES] = [0; MAX_PROCESSES];

/// Retrieve the thread arg for a given table slot (called from thread entry trampoline in userland).
pub fn get_thread_arg(idx: usize) -> u64 {
    unsafe { THREAD_ARGS[idx] }
}

/// Create a thread in the same address space as the current process.
///
/// - `entry`     : user VA of thread function (ring-3)
/// - `stack_top` : user VA of thread stack top (caller must allocate via SYS_MMAP)
/// - `arg`       : value to pass in rdi when thread starts
///
/// Returns the new thread's pid, or None on failure.
pub fn create_thread(entry: u64, stack_top: u64, arg: u64) -> Option<u32> {
    // Borrow fields from parent before allocating a new slot.
    let (parent_cr3, parent_pid, parent_caps, parent_iflow, parent_pcid) = {
        let parent = pid::current_descriptor()?;
        (parent.cr3, parent.pid, parent.caps, parent.iflow, parent.pcid)
    };

    let (idx, tid) = pid::allocate_process_slot()?;

    // Allocate a separate kernel stack for the thread.
    let kernel_stack = match lifecycle::alloc_kernel_stack(idx) {
        Some(k) => k,
        None => {
            pid::release_slot(idx);
            return None;
        }
    };

    // Build a TrapFrame pointing at the thread entry.
    let trap_frame = TrapFrame {
        rip: entry,
        cs: (gdt::USER_CS | 3) as u64,
        rflags: 0x202, // IF set
        rsp: stack_top,
        ss: (gdt::USER_SS | 3) as u64,
    };

    let mut pcb = ProcessDescriptor::new(
        tid,
        ProcessState::Runnable,
        parent_cr3,  // share parent's address space — no new CR3
        kernel_stack,
        trap_frame,
    );
    pcb.caps = parent_caps;
    pcb.iflow = parent_iflow;
    pcb.thread_group = parent_pid; // mark as member of parent's thread group
    pcb.pcid = parent_pcid;        // share PCID (same CR3)

    // Stash the thread argument; userland reads it via thread-local convention.
    unsafe { THREAD_ARGS[idx] = arg; }

    pid::put_descriptor(idx, pcb);
    scheduler::enqueue_runqueue(idx);

    crate::arch::serial::write_str("[thread] created tid=");
    crate::arch::serial::write_hex(tid as u64);
    crate::arch::serial::write_str(" entry=");
    crate::arch::serial::write_hex(entry);
    crate::arch::serial::write_str(" stack_top=");
    crate::arch::serial::write_hex(stack_top);
    crate::arch::serial::write_str("\r\n");

    Some(tid)
}
