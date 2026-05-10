# RogueOS — Current Status

Last updated: 2026-05-10

---

## What Is Verified and Running

All items below are confirmed working under QEMU (q35, 128 MiB, OVMF).
Serial output and syscall round-trip count validate end-to-end operation.

### Boot

- Custom UEFI bootloader (`boot.efi`) loads `kernel.elf` from ESP
- `startup.nsh` auto-launches the bootloader from the UEFI shell
- `BootInfo` carries framebuffer base, memory map, RSDP, SMBIOS pointers
- Boot-to-Cogman prompt: under 2 seconds in QEMU

### Kernel Init

- IDT (64-entry, with stubs for all vectors), GDT (kernel CS/DS + user CS/DS), TSS
- SYSCALL/SYSRET path via LSTAR/STAR/SFMASK MSRs
- AMD SME detection via CPUID 0x8000001F (graceful skip if unavailable)
- PS/2 keyboard and mouse drivers — scan-code → `KeyEvent` ring
- COM1 serial (0x3F8) — all kernel + userland output goes here
- AMD PMU: CR4.PCE set, RDPMC available from ring 3

### Memory

- **Buddy allocator** — seeded from UEFI conventional memory regions
- **4-level paging** — kernel identity mapped at 1 MiB, page table pool in .bss
- **Per-process CR3** — each process gets a shallow-copied PML4; PD[5] (0xA00000+) and PML4[255] (user stack) are private; PD[0–4] (kernel .text/.bss) are shared read-only
- **ELF loader** — handles multiple PT_LOAD segments including overlapping pages (frame reuse, copy-len capped to remaining page space)
- **Anonymous memory** — SYS_MMAP / SYS_MUNMAP backed by buddy allocator
- **Shared memory** — SYS_SHM_CREATE / SYS_SHM_DESTROY, cross-process VA mapping

### Processes

- **PID table** — 64 slots, static array
- **EEVDF scheduler** — Earliest Eligible Virtual Deadline First, nice levels -20..+19
- **Lifecycle** — `SYS_SPAWN` (by program ID), `SYS_EXIT`, `SYS_WAITPID`
- **IPC** — per-process 64-slot `RwmMsg` ring; `SYS_IPC_SEND` / `SYS_IPC_RECV`
- **Kernel stack canary** — checked on every syscall entry

### Security

- **Capability model** — `CapSet` bitmask in PCB; 19 defined bits; checked before every sensitive syscall; `SYS_CAP_GRANT`, `SYS_CAP_REVOKE`, `SYS_CAP_QUERY`
- **Information flow control** — `IflowLabel` (secrecy + integrity) in PCB; `can_flow()` enforced at `SYS_IPC_SEND` and spawn; `SYS_IFLOW_GET/TAINT/DECLASSIFY/ENDORSE`
- **Spawn inheritance** — `child_caps = parent_caps & requested_mask`; `child_label = parent_label`

### Display

- **GOP framebuffer** — blit, fill, clear, flush via `SYS_FB_*`
- **Surface protocol** — create, attach, commit, z-order, destroy
- **Compositor** — `SYS_CLAIM_COMPOSITOR` (first-caller-wins), `SYS_COMPOSITE_ALL` (z-ordered blit to hardware)
- **Backbuffer** — compositor maps its own RAM buffer; flushes to MMIO once per frame

### Userland (verified running)

| Binary | PID | Confirmed behaviour |
|--------|-----|---------------------|
| `cogman` | 1 | Boots, prints persona, spawns wm, supervisor loop running |
| `wm` | 2 | Claims compositor, renders initial scene, tiling layout active |

Syscall heartbeat (logged every 1000 calls) confirms continuous ring-3 round-trips without faults or hangs.

---

## What Exists But Is Unverified on Real Hardware

- **NVMe driver** — MMIO submit/completion queue, polling mode; code complete; no physical NVMe tested
- **SimpleFS / VFS** — open, read, write, close, lseek, unlink; backed by NVMe; same caveat
- **USB/xHCI** — controller enumeration stub; not integrated into input path

---

## What Is Not Yet Implemented

| Feature | Notes |
|---------|-------|
| RogueFS | Planned log-structured, checksummed, capability-addressed FS |
| SMP | Single-core only; per-CPU runqueue and work-stealing not started |
| Network stack | No NIC driver, no TCP/IP |
| Formal verification | No Prusti annotations yet |
| Self-hosting | Cannot compile itself |

---

## Address Space

```
0x0010_0000   Kernel .text
0x0011_f000   Kernel .rodata
0x0015_5000   Kernel .data
0x0015_9000   Kernel .bss  ──┐
0x0048_2000   PT_POOL         │  all inside .bss
0x0068_4000   per-CPU state   │
0x0069_5000   .bss end      ──┘
──────────────────────────────────
0x00A0_0000   USER_LOAD_BASE (PD[5], private to process)
0x7FFF_FFFF_F000  USER_STACK_TOP (PML4[255], grows down, 8 pages)
```

---

## Program Registry

Programs are embedded as `include_bytes!` in `kernel/init/programs.rs` and loaded on demand via `SYS_SPAWN(program_id, cap_mask)`.

| ID | Binary | Default caps | Role |
|----|--------|-------------|------|
| 0  | cogman | ALL | Init supervisor (PID 1) |
| 1  | wm | COMPOSITOR\_WM | Window manager |
| 2  | session | COMPOSITOR\_WM | Compositor session |
| 3  | shell | SHELL | Interactive shell |
| 4  | fbtest | DISPLAY | Framebuffer smoke test |
| 5  | editor | FS\_READ\|FS\_WRITE\|DISPLAY | Text editor |
| 6  | viewer | FS\_READ\|DISPLAY | File viewer |
| 7  | copy | FS\_READ\|FS\_WRITE | File copy |
| 8  | monitor | PROC\_INFO\|PERF | Process monitor |
| 9  | exit | — | Minimal exit stub (testing) |
| 10 | shutdown | REBOOT | Reboot / halt |
| 11 | init | SPAWN\|IPC\_SEND\|IPC\_RECV | Legacy steward (fallback) |
