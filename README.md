# RogueOS

A clean-room, Rust-only operating system for x86_64. No Linux, no libc, no POSIX.

Targets developers, security researchers, and power users who want a system
that is fully auditable from firmware handoff to user keystroke.

---

## What Works Today

| Subsystem | Status |
|-----------|--------|
| UEFI boot (custom `boot.efi`) | ✅ Working |
| Kernel init — IDT, GDT, TSS, SYSCALL MSR | ✅ Working |
| AMD SME detection and opt-in | ✅ Working |
| Physical memory — buddy allocator | ✅ Working |
| Virtual memory — per-process CR3, 4-level paging | ✅ Working |
| ELF loader — multi-segment, overlapping PT_LOAD | ✅ Working |
| EEVDF scheduler | ✅ Working |
| Process lifecycle — spawn, exit, waitpid | ✅ Working |
| Syscall round-trip (SYSCALL/SYSRET) | ✅ Working |
| PS/2 keyboard + mouse | ✅ Working |
| Framebuffer — GOP, fill, blit, flush | ✅ Working |
| Surface protocol — create, attach, commit, z-order | ✅ Working |
| Compositor — SYS_CLAIM_COMPOSITOR, SYS_COMPOSITE_ALL | ✅ Working |
| IPC — typed 64-byte RwmMsg ring per process | ✅ Working |
| Capability model — CapSet bitmask, grant/revoke | ✅ Working |
| Information flow control — IflowLabel, secrecy + integrity axes | ✅ Working |
| Cogman (PID 1) — supervisor + British AI persona | ✅ Working |
| Window manager (PID 2) — tiling, multi-tag, keyboard-driven | ✅ Working |
| Anonymous memory — SYS_MMAP / SYS_MUNMAP | ✅ Working |
| Shared memory — SYS_SHM_CREATE / SYS_SHM_DESTROY | ✅ Working |
| Hardware breakpoints (DR0–DR3) | ✅ Working |
| AMD PMU performance counters | ✅ Working |
| Real-time clock | ✅ Working |
| NVMe driver + VFS + SimpleFS | ⚠️ Code complete, untested on hardware |
| USB/xHCI | 🔲 Stub |
| Network stack | 🔲 Not started |
| SMP / multi-core | 🔲 Not started |

---

## Security Model

RogueOS runs two complementary security models simultaneously, both enforced in the kernel on every cross-process operation.

### Capability Model

Every process carries a `CapSet` — a 64-bit bitmask. Each syscall that touches a sensitive resource checks the relevant bit before proceeding. A process with no capability for an operation gets `SYSERR_PERM` and never reaches the handler.

```
Cogman (PID 1)  →  CapSet::ALL            (root of capability tree)
WM   (PID 2)    →  DISPLAY|INPUT|COMPOSITOR|SPAWN|IPC|SHM
App             →  DISPLAY|INPUT|IPC|SHM  (typical desktop app)
```

Spawn inheritance: `child_caps = parent_caps & requested_mask`. A process can never give a child more authority than it has itself.

Control syscalls: `SYS_CAP_GRANT`, `SYS_CAP_REVOKE`, `SYS_CAP_QUERY` — all require `CAP_GRANT`.

### Information Flow Control (IFC)

Every process also carries an `IflowLabel` with two orthogonal axes:

- **Secrecy** — which sensitive data categories this process holds. A process tagged `CREDENTIAL` can only write to sinks that are equally tagged — no write-down.
- **Integrity** — which trust levels this process provides. A high-integrity sink rejects writes from a low-integrity source — no write-up.

Flow rule enforced at `SYS_IPC_SEND` and `SYS_SPAWN`:

```
can_flow(src → dst) ⟺
    (src.secrecy  & !dst.secrecy)  == 0   // dst is cleared for src's secrets
 && (dst.integrity & !src.integrity) == 0  // src meets dst's integrity demands
```

Default labels:

```
Cogman  →  secrecy=0 (public),   integrity=MAX (fully trusted)
WM      →  inherits Cogman's label at spawn
User app→  secrecy=SESSION,      integrity=0   (after self-taint)
```

Label operations: any process can raise its own secrecy (taint itself). Lowering secrecy requires `CAP_DECLASSIFY`. Raising another process's integrity requires `CAP_ENDORSE`.

---

## Repository Layout

```
rogueos/
├── lib/                    Shared ABI: syscall numbers, types, error codes, cap bits
├── boot/                   UEFI bootloader — exits boot services, jumps to kernel
├── kernel/
│   ├── arch/x86_64/        GDT, IDT, TSS, SYSCALL MSR, PS/2, serial, SME, PMU
│   ├── capability/         CapSet type, require() macro, Cogman journal
│   ├── iflow/              IflowLabel type, flow check, IFC syscall handlers
│   ├── memory/             Buddy allocator, 4-level paging, heap, virtual spaces
│   ├── process/            PID table, EEVDF scheduler, ELF loader, IPC rings
│   ├── syscall/dispatcher/ Per-namespace syscall handlers
│   ├── drivers/            Framebuffer, NVMe, TTY, input ring
│   ├── display/            Display server, compositor, surface protocol
│   ├── fs/                 VFS, SimpleFS
│   └── init/               kernel_main, program registry, panic handler
├── userland/
│   ├── src/lib.rs          Syscall wrappers + bump allocator
│   ├── ldscripts/          Per-binary linker scripts (0xA00000 load base)
│   └── src/bin/
│       ├── cogman/         Init supervisor + AI adviser (PID 1)
│       ├── wm.rs           Window manager (PID 2)
│       ├── rogue_ds.rs     Display server
│       ├── session.rs      Compositor session
│       ├── shell.rs        Interactive shell
│       ├── editor.rs       Text editor
│       ├── monitor.rs      Process + PMU monitor
│       └── ...
├── roguewm/                Linux-hosted WM prototype (Rust, X11/Wayland)
├── docs/                   Architecture, syscall ABI, design notes
└── c-sdk/                  C userland SDK (libk + kwm headers)
```

---

## Quick Start

### Requirements

```sh
rustup toolchain install nightly
rustup target add x86_64-unknown-none x86_64-unknown-uefi --toolchain nightly
rustup component add rust-src --toolchain nightly
apt install qemu-system-x86 ovmf lld   # Debian/Ubuntu
```

### Build

```sh
make image
```

This builds lib → userland → kernel → boot.efi and assembles the UEFI FAT image under `build/uefi-boot/`.

### Run

```sh
make run
```

Or manually with QEMU:

```sh
qemu-system-x86_64 \
  -m 128 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
  -drive format=raw,file=fat:rw:build/uefi-boot \
  -machine q35 -cpu qemu64 \
  -serial stdio \
  -display gtk \
  -no-reboot
```

### Debug (GDB)

```sh
make debug
# In another terminal:
rust-gdb \
  -ex 'target remote :1234' \
  -ex 'symbol-file target/x86_64-unknown-none/release/kernel' \
  target/x86_64-unknown-none/release/kernel
```

---

## Boot Sequence

```
UEFI firmware
  └── boot.efi
        Locate kernel.elf on ESP (FAT)
        Query GOP framebuffer
        Capture UEFI memory map
        Write BootInfo → ExitBootServices → jump to kernel_main
          └── kernel/init/main.rs
                Phase 0   IDT, GDT, TSS, SYSCALL MSR
                Phase 0b  AMD SME detection
                Phase 1   PS/2 keyboard + mouse
                Phase 2   Kernel heap
                Phase 2b  AMD PMU
                Phase 3   NVMe driver
                Phase 4   VFS mount
                Phase 5   Framebuffer (GOP)
                Phase 6   Register userland ELF images
                Phase 7   Spawn Cogman → run_first_process()
                            └── cogman (PID 1, ring 3)
                                  Spawn wm (PID 2)
                                  Supervisor loop
```

---

## Address Space Layout

```
0x0010_0000   Kernel load base (.text)
0x0011_f000   Kernel .rodata
0x0015_5000   Kernel .data
0x0015_9000   Kernel .bss  (ends ~0x0069_5000)
0x0048_2000   Page table pool (PT_POOL, inside .bss)
0x0068_4000   Kernel per-CPU state
──────────────────────────────────────────
0x00A0_0000   User ELF load base (USER_LOAD_BASE)
              PD[5] of process CR3 — no kernel data here
0x7FFF_FFFF_F000   User stack top (USER_STACK_TOP, grows down)
```

Each process gets its own CR3. Kernel mappings (PD[0]–PD[4]) are shallow-copied from the kernel CR3 and shared read-only; PD[5] (user ELF region) and PML4[255] (user stack) are private to the process.

---

## Syscall ABI

All syscalls use `SYSCALL`/`SYSRET`. Registers:

| Register | Role |
|----------|------|
| `rax` | Syscall number (in) / return value (out) |
| `rdi` | Arg 1 |
| `rsi` | Arg 2 |
| `rdx` | Arg 3 |
| `r10` | Arg 4 (rcx is clobbered by SYSCALL instruction) |
| `r8`  | Arg 5 |
| `r9`  | Arg 6 |

Return: `0` or positive on success; negative `SYSERR_*` on failure.

Syscall namespaces:

| Range | Namespace |
|-------|-----------|
| `0x100–0x108` | I/O — read, write, open, close, lseek, unlink, fsync, list |
| `0x200–0x21C` | Graphics — framebuffer, surface protocol, compositor, SHM |
| `0x301` | Process — spawn |
| `0x302–0x304` | Process — getpid, waitpid, get\_proc\_info |
| `0x320–0x321` | IPC — send, recv |
| `0x400–0x402` | Debug — hardware breakpoints |
| `0x410–0x412` | Perf — AMD PMU counters |
| `0x420` | Scheduler — set\_nice |
| `0x421` | Time — gettime |
| `0x430–0x431` | Memory — mmap, munmap |
| `0x500–0x502` | Capability — grant, revoke, query |
| `0x510–0x511` | Journal — write, read |
| `0x520–0x523` | IFC — get, taint, declassify, endorse |

Full details: [docs/syscall-abi.md](docs/syscall-abi.md)

---

## Cogman (PID 1)

Cogman is the init supervisor and system butler. It is the first userland process, born with all capabilities and a public/fully-trusted IFC label.

```
_start()
  greet()                    prints banner + persona introduction
  supervisor_init()          registers services: wm, session, shell
  start_pending()            spawns wm (PID 2) via SYS_SPAWN
  loop:
    reap_dead()              SYS_WAITPID(ANY, WNOHANG) — updates service state
    tick_restarts()          counts down restart delays
    start_pending()          spawns anything due for restart
    handle_ipc()             drains RwmMsg queue (CogCtrl messages)
    report_if_quiet()        periodic "all quiet" heartbeat
```

Restart policies: `Never`, `OnFailure` (non-zero exit), `Always`.

Any process can send a `CogCtrl` IPC message to PID 1 to query or control services.

Cogman also holds `CAP_DECLASSIFY` and `CAP_ENDORSE` — the only process that can change IFC labels on other processes.

---

## Capability Bits

| Constant | Bit | Controls |
|----------|-----|---------|
| `SPAWN` | 0 | `SYS_SPAWN` |
| `REBOOT` | 1 | `SYS_REBOOT` |
| `DISPLAY` | 2 | Framebuffer, surface ops |
| `INPUT` | 3 | `SYS_POLL_INPUT`, `SYS_POLL_MOUSE` |
| `IPC_SEND` | 4 | `SYS_IPC_SEND` |
| `IPC_RECV` | 5 | `SYS_IPC_RECV` |
| `FS_READ` | 6 | File reads |
| `FS_WRITE` | 7 | File writes |
| `PERF` | 8 | AMD PMU counters |
| `HW_BP` | 9 | Hardware breakpoints |
| `COMPOSITOR` | 10 | `SYS_CLAIM_COMPOSITOR`, `SYS_COMPOSITE_ALL` |
| `GRANT` | 11 | `SYS_CAP_GRANT`, `SYS_CAP_REVOKE` |
| `PROC_INFO` | 12 | `SYS_GET_PROC_INFO` |
| `JOURNAL` | 13 | `SYS_JOURNAL_WRITE`, `SYS_JOURNAL_READ` |
| `SCHED` | 14 | `SYS_SET_NICE` |
| `KILL` | 15 | Reserved (future `SYS_KILL`) |
| `SHM` | 16 | `SYS_SHM_CREATE`, `SYS_SHM_DESTROY` |
| `DECLASSIFY` | 17 | `SYS_IFLOW_DECLASSIFY` |
| `ENDORSE` | 18 | `SYS_IFLOW_ENDORSE` |

---

## IFC Tags

**Secrecy** (process holds this category of sensitive data):

| Tag | Bit | Meaning |
|-----|-----|---------|
| `CREDENTIAL` | 0 | Password / key material |
| `SESSION` | 1 | Per-session state |
| `NETWORK` | 2 | Untrusted network-origin data |
| `FILE` | 3 | Persistent storage data |
| `DEBUG` | 4 | Kernel trace / debug output |

**Integrity** (process produces data trusted at this level):

| Tag | Bit | Meaning |
|-----|-----|---------|
| `KERNEL` | 0 | Kernel-generated data |
| `COGMAN` | 1 | Verified by Cogman |
| `SIGNED` | 2 | Cryptographically signed |

---

## Building from Source

`rust-toolchain.toml` pins the nightly toolchain. `make image` is the single entry point:

```sh
make image        # build everything + assemble UEFI image
make run          # build + launch QEMU (serial → stdio, gtk display)
make debug        # build + QEMU with GDB server on :1234
make force-rebuild # touch kernel/build.rs and rebuild (clears cargo cache)
```

Serial output is the primary observability channel. All kernel subsystems prefix their output:

```
[KRN]     kernel init / lifecycle
[buddy]   physical allocator
[PTW]     page table walker
[CAP]     capability denial
[IFC]     information flow denial
[Cogman]  init supervisor
[sched]   scheduler ticks
```

---

## Roadmap

| Phase | Goal | Status |
|-------|------|--------|
| Per-process memory isolation | Per-CR3, guard pages, `#PF → kill` | ✅ Done |
| Capability kernel | CapSet per process, grant/revoke | ✅ Done |
| Information flow control | IflowLabel, secrecy + integrity axes | ✅ Done |
| Anonymous + shared memory | `SYS_MMAP`, `SYS_MUNMAP`, `SYS_SHM_*` | ✅ Done |
| Display + compositor | Surface protocol, RDP compositor | ✅ Done |
| Persistent storage | RogueFS — log-structured, checksummed | 🔲 Next |
| SMP | Per-CPU runqueues, work-stealing | 🔲 Planned |
| Network stack | TCP/QUIC + capability sockets | 🔲 Planned |
| Formal verification | Prusti invariants on critical paths | 🔲 Planned |
| Self-hosting | Compile RogueOS on RogueOS | 🔲 Long-term |

---

## Licence

RogueOS is **free for individuals, students, researchers, non-profits, and small businesses** (annual revenue under USD $1M).

Enterprise use, commercial products, embedded/OEM, and SaaS deployments require a commercial licence.

See [LICENSE](LICENSE) for the full terms.
