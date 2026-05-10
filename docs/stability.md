# RogueOS — Stability & Daily Driver Roadmap

Last updated: 2026-05-10

---

## Current State Summary

The kernel architecture is solid: capability model, IFC labels, EEVDF scheduler with LAPIC
timer, per-process CR3, RogueFS (journaled + capability-aware), blocking IPC, signals, threads,
and a working WM + compositor are all in place. The three biggest gaps between today and a daily
driver are **USB input** (can't type on real hardware), **network** (completely isolated), and
**true async preemption** (correctness gap on CPU-bound code).

---

## Stability Blockers

These must be fixed before the OS can be considered stable.

### 1. True Async Preemption

**Current:** Preemption fires only at syscall return. A process spinning in a tight user-mode
loop (no syscalls) holds the CPU forever.

**Fix:** Full interrupt-context context switch — save all 15 GP registers + SSE state on timer
IRQ, switch CR3 + RSP to the next process, restore and `IRETQ`. The LAPIC timer infrastructure
is in place (`apic.rs`, `PREEMPT_PENDING`); what's missing is the register-save trampoline in
the IRQ0 stub.

**Files:** `kernel/arch/x86_64/exceptions.rs` (irq0_stub), `kernel/process/context/`

---

### 2. SMP / Multi-Core

**Current:** Every global is `static mut` with no synchronization. All cores are ignored after
boot — the OS runs on BSP only.

**Fix:**
1. AP bringup via SIPI sequence (read AP count from MADT ACPI table)
2. Per-CPU stacks and IDT
3. Spinlocks on all shared state (process table, buddy allocator, IPC queues, PT pool)
4. Per-CPU EEVDF runqueues with work-stealing

**Files:** New `kernel/arch/x86_64/smp.rs`, `kernel/sync/spinlock.rs`, all `static mut` sites

---

### 3. OOM Handling

**Current:** `alloc_frame()` returns `None` on exhaustion. Most callers `expect()` or fail
silently. Memory exhaustion causes undefined behavior.

**Fix:** OOM killer — when `alloc_frame()` fails, pick the lowest-priority non-Cogman process,
send `SIGKILL`, free its page tables and physical frames, retry. Log the kill to serial.

**Files:** `kernel/memory/physical/buddy.rs`, new `kernel/memory/oom.rs`

---

### 4. USB / HID

**Current:** The xHCI driver is a stub. PS/2 is absent on hardware made after ~2015.
Without USB input the keyboard and mouse don't work on real machines.

**Fix:** Implement xHCI controller init, ring management, HID class driver, and USB keyboard +
mouse report parsing. Plug into the existing `KeyEvent` / `MouseEvent` input ring.

**Files:** New `kernel/drivers/usb/xhci.rs`, `kernel/drivers/usb/hid.rs`

---

### 5. Real Hardware Boot / APIC Calibration

**Current:** APIC timer initial count is hardcoded to QEMU's ~1 GHz bus frequency (~30 Hz).
On real hardware the bus frequency varies widely; the timer rate will be wrong.

**Fix:** TSC-based APIC calibration at boot — spin for a known number of PIT ticks, count APIC
timer decrements, derive the correct initial count for a 4 ms period.

**Files:** `kernel/arch/x86_64/apic.rs` (`init()`), `kernel/arch/x86_64/pit.rs` (new)

---

## Daily Driver Requirements

### 6. Terminal Emulator

**Current:** No VT100/ANSI escape processing. Can't position the cursor, display color, or
scroll. No standard CLI tool works without this.

**Fix:** VT100/ANSI state machine in the terminal binary: cursor positioning (`ESC[H`), color
(`ESC[3Xm`), erase (`ESC[2J`), scroll, backspace, CR/LF. Backed by the surface protocol.

**Files:** `userland/src/bin/terminal.rs`

---

### 7. Network Stack

**Current:** No NIC driver, no TCP/IP, no DNS. The OS is completely isolated.

**Fix (phased):**
1. virtio-net driver (QEMU) and/or e1000 (real HW)
2. Ethernet + ARP
3. IPv4 + ICMP
4. UDP + TCP
5. TLS 1.3 (or defer to userland)

**Files:** New `kernel/drivers/net/`, new `kernel/net/`

---

### 8. Font Rendering

**Current:** No glyph rasterization. The WM and terminal cannot draw readable text without a
font subsystem.

**Fix:** Embed a small bitmap font (8×16 glyphs, ASCII + Latin-1) in the kernel image.
Expose a `draw_char(surface, x, y, ch, fg, bg)` helper in the display library.

**Files:** New `userland/src/font.rs`, `userland/ldscripts/` font data

---

### 9. ACPI

**Current:** RSDP pointer is captured from UEFI but ACPI tables are never parsed. No power
management, no CPU frequency control, no graceful shutdown from the power button.

**Fix (minimum):**
1. Parse RSDT/XSDT to find MADT (for SMP AP count and IOAPIC addresses)
2. Parse FADT for shutdown port (SLP_TYPa/SLP_EN) — enables `poweroff`
3. APIC timer calibration from HPET or PM timer

**Files:** New `kernel/acpi/`, `kernel/init/main.rs`

---

### 10. PCIe Enumeration

**Current:** NVMe BAR0 is passed from the bootloader. No general PCI config space scanning.
Cannot discover GPU, NIC, USB controllers, audio, or any device not hardcoded.

**Fix:** PCI config space enumeration (bus/device/function scan), device class matching, BAR
reading and mapping. Required before any new hardware driver can be written.

**Files:** New `kernel/drivers/pci/mod.rs`, `kernel/drivers/pci/config.rs`

---

### 11. Process Memory Limits

**Current:** No `rlimit`. A runaway process can exhaust all physical RAM with no consequence.

**Fix:** Per-process frame count in `ProcessDescriptor`. Check against a limit in
`alloc_frame()` before allocating. Default limit: 32 MB per process. `SYS_SETRLIMIT` to
adjust (requires `CAP_SCHED` or a new `CAP_RESOURCE`).

**Files:** `kernel/process/process.rs`, `kernel/memory/physical/buddy.rs`

---

### 12. Shell Usability

**Current:** The shell has no command history, no tab completion, no pipes, no redirection,
no background jobs, no environment variables, and no `Ctrl+C` signal delivery.

**Fix (minimum viable shell):**
- Command history (up/down arrow, stored in RogueFS)
- `Ctrl+C` → send `SIGTERM` to foreground process
- Pipe (`|`) via anonymous IPC channel between two spawned processes
- Output redirection (`>`, `>>`, `<`)

**Files:** `userland/src/bin/shell.rs`

---

### 13. Load ELFs from Disk

**Current:** All programs are embedded as `include_bytes!` in the kernel image. Adding a new
program requires recompiling the kernel. There is no way to run arbitrary ELFs from RogueFS.

**Fix:** `SYS_EXEC(path)` — read ELF from RogueFS, load into a new process, replace the
calling process's address space (or spawn a child). This decouples the program set from the
kernel binary.

**Files:** `kernel/syscall/dispatcher/process.rs`, `kernel/process/loader/elf.rs`

---

### 14. Persistent Configuration

**Current:** All state is lost on reboot. Cogman's journal survives (4 KB), but no general
config persistence.

**Fix:** Write WM keybindings, shell history, and Cogman service manifest to RogueFS on
shutdown. Read them on boot. Use a simple key=value format stored in `/config`.

**Files:** `userland/src/bin/cogman/`, `userland/src/bin/wm.rs`

---

### 15. Clipboard

**Current:** No copy/paste between processes.

**Fix:** A Cogman-managed clipboard service: processes send `CogClipboard{set,get}` IPC
messages. The service holds the current clipboard contents in a 64 KB static buffer.

**Files:** `userland/src/bin/cogman/supervisor.rs`, `lib/src/lib.rs` (new IPC message type)

---

### 16. Audio

**Current:** No sound subsystem.

**Fix:** Intel HDA or AC'97 driver → PCM ring buffer → `SYS_AUDIO_WRITE` syscall.
For a minimal implementation: beep via PIT channel 2 is sufficient for notifications.

**Files:** New `kernel/drivers/audio/`

---

## Prioritized Sprint Plan

```
Sprint 1 — Kernel Stability
  ├─ Full async preemption (interrupt-context context switch)
  ├─ APIC timer calibration (TSC / PIT-based, real HW safe)
  └─ OOM killer

Sprint 2 — Real Hardware
  ├─ USB xHCI + HID (keyboard + mouse)
  ├─ PCIe enumeration
  └─ ACPI (shutdown, MADT, PM timer)

Sprint 3 — Usable Shell
  ├─ VT100 terminal emulator + bitmap font
  ├─ Shell: history, pipes, redirection, Ctrl+C
  └─ Load ELFs from disk (SYS_EXEC)

Sprint 4 — Network
  ├─ virtio-net (QEMU) + e1000 (real HW)
  └─ IPv4 + TCP/IP stack

Sprint 5 — SMP
  ├─ AP bringup (SIPI)
  ├─ Spinlocks on all shared kernel state
  └─ Per-CPU runqueues + work stealing

Sprint 6 — Polish
  ├─ Persistent config (RogueFS)
  ├─ Clipboard manager (Cogman IPC service)
  ├─ Process memory limits
  └─ Audio (PIT beep minimum, HDA full)
```

---

## What Already Works

For reference: the following are confirmed working in QEMU and do not need further stability
work before proceeding with the sprints above.

| Feature | Status |
|---------|--------|
| UEFI boot + startup.nsh | Done |
| Buddy physical allocator | Done |
| Per-process CR3, 4-level paging | Done |
| ELF loader (multi-segment, overlapping PT_LOAD) | Done |
| EEVDF scheduler + LAPIC timer (~30 Hz) | Done |
| Cooperative preemption (syscall-boundary) | Done |
| Capability model (19 bits, enforced everywhere) | Done |
| Information flow control (secrecy + integrity) | Done |
| Cogman supervisor (PID 1) | Done |
| Window manager (PID 2, tiling) | Done |
| Framebuffer + surface protocol + compositor | Done |
| Blocking IPC (sleep/wake on IpcRecv) | Done |
| Signals (SIGKILL, SIGSEGV, SIGTERM, SIGCHLD) | Done |
| Threads (shared CR3, own stack + scheduler slot) | Done |
| RogueFS (journaled, capability-aware, crash-safe) | Done |
| Anonymous memory (SYS_MMAP / SYS_MUNMAP) | Done |
| Hardware breakpoints (DR0–DR3) | Done |
| AMD PMU performance counters | Done |
| PS/2 keyboard + mouse | Done |
