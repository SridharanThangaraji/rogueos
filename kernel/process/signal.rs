//! Minimal signal delivery for RogueOS.
//!
//! Signals are delivered as pending bits in the PCB. On every syscall return
//! (and on timer tick for blocked processes), pending signals are checked and
//! default actions applied.

pub use libs::signal::{SIGKILL, SIGSEGV, SIGTERM, SIGCHLD};

/// Check and deliver pending signals for the process at `idx`.
/// Called on syscall return path. Returns true if the process should be killed.
pub fn deliver_pending(idx: usize) -> bool {
    let pcb = match crate::process::pid::get_descriptor_mut(idx) {
        Some(p) => p,
        None => return false,
    };
    let pending = pcb.pending_signals;
    if pending == 0 {
        return false;
    }

    // SIGKILL / SIGSEGV: kill the process unconditionally.
    if (pending & SIGKILL) != 0 || (pending & SIGSEGV) != 0 {
        crate::arch::serial::write_str("[SIG] killing pid=");
        crate::arch::serial::write_hex(pcb.pid as u64);
        crate::arch::serial::write_str(" signal=");
        crate::arch::serial::write_hex(pending as u64);
        crate::arch::serial::write_str("\r\n");
        pcb.pending_signals = 0;
        return true;
    }
    // SIGTERM: kill (no user handlers yet).
    if (pending & SIGTERM) != 0 {
        pcb.pending_signals &= !SIGTERM;
        return true;
    }
    // SIGCHLD: ignore (default action).
    if (pending & SIGCHLD) != 0 {
        pcb.pending_signals &= !SIGCHLD;
    }
    false
}

/// Send signal `sig` to the process at table index `idx`.
/// Wakes the process if it is blocked so the signal can be delivered.
pub fn send_signal(idx: usize, sig: u32) {
    if let Some(pcb) = crate::process::pid::get_descriptor_mut(idx) {
        pcb.pending_signals |= sig;
        // Wake a blocked process so it can receive the signal.
        if matches!(pcb.state, crate::process::process::ProcessState::Blocked(_)) {
            crate::process::lifecycle::wake_process(idx);
        }
    }
}
