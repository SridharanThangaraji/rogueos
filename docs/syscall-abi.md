# Syscall ABI Reference

RogueOS uses the x86_64 `SYSCALL`/`SYSRET` fast path.
Syscall numbers are defined in `lib/src/lib.rs` and shared between kernel and userland.

---

## Calling Convention

| Register | Role |
|----------|------|
| `rax` | Syscall number (in) / return value (out) |
| `rdi` | Argument 1 |
| `rsi` | Argument 2 |
| `rdx` | Argument 3 |
| `r10` | Argument 4 (`rcx` is clobbered by the `SYSCALL` instruction) |
| `r8`  | Argument 5 |
| `r9`  | Argument 6 |

Return value: `0` or positive on success; negative `SYSERR_*` on failure.

All user pointers are validated against the calling process's CR3 before access.
An invalid pointer returns `SYSERR_INVAL`; it does not fault the kernel.

Inline-asm wrappers in `userland/src/lib.rs` must declare `out("rcx") _` and
`out("r11") _` clobbers — the `SYSCALL` instruction overwrites both registers.

---

## Error Codes

| Constant | Value | Meaning |
|----------|-------|---------|
| `SYSERR_INVAL` | −1 | Invalid argument or unsupported operation |
| `SYSERR_NOENT` | −2 | No such file, process, or entry |
| `SYSERR_BADFD` | −3 | Bad file descriptor |
| `SYSERR_MFILE` | −4 | Too many open files |
| `SYSERR_NOMEM` | −5 | Out of memory or queue slots |
| `SYSERR_PERM`  | −13 | Permission denied (capability or IFC check failed) |
| `SYSERR_AGAIN` | −11 | Resource temporarily unavailable (try again) |

---

## I/O — 0x100

### `SYS_READ` = 0x100
```
rdi: fd (u32)
rsi: buf (*mut u8)
rdx: len (usize)
→   bytes read, or negative error
```

### `SYS_WRITE` = 0x101
```
rdi: fd (u32)   [1 = serial stdout]
rsi: buf (*const u8)
rdx: len (usize)
→   bytes written, or negative error
```

### `SYS_OPEN` = 0x102
```
rdi: path (*const u8)
rsi: path_len (usize)   [0 = null-terminated]
rdx: flags (u32)        [O_RDONLY=0, O_WRONLY=1, O_RDWR=2, O_CREAT=0x40, O_TRUNC=0x200]
→   fd (positive), or negative error
```

### `SYS_CLOSE` = 0x103
```
rdi: fd (u32)
→   0, or negative error
```

### `SYS_LSEEK` = 0x104
```
rdi: fd (u32)
rsi: offset (i64)
rdx: whence (u32)   [SEEK_SET=0, SEEK_CUR=1, SEEK_END=2]
→   new offset, or negative error
```

### `SYS_UNLINK` = 0x105
```
rdi: path (*const u8)
rsi: path_len (usize)
→   0, or negative error
```

### `SYS_FSYNC` = 0x106
```
rdi: fd (u32)
→   0, or negative error
```

### `SYS_LIST_ROOT` = 0x107
```
rdi: buf (*mut u8)
rsi: capacity (usize)
→   bytes written, or negative error
```

### `SYS_REBOOT` = 0x108
Requires `CAP_REBOOT`.
```
rdi: mode (u32)   [0=halt, 1=reboot]
→   does not return on success; negative error otherwise
```

### `SYS_EXIT` = 0x109
```
rdi: status (i32)
→   never returns
```

---

## Graphics — 0x200

All graphics syscalls require `CAP_DISPLAY` unless noted.

### `SYS_POLL_INPUT` = 0x200
Requires `CAP_INPUT`.
```
rdi: out (*mut KeyEvent)
→   1 if event written, 0 if queue empty, or negative error
```

### `SYS_FB_CLEAR` = 0x201
```
rdi: colour (u32, ARGB)
→   0, or negative error
```

### `SYS_FB_FILL_RECT` = 0x202
```
rdi: x (u32)
rsi: y (u32)
rdx: w (u32)
r10: h (u32)
r8:  colour (u32, ARGB)
→   0, or negative error
```

### `SYS_FB_FLUSH` = 0x203
```
→   0, or negative error
```

### `SYS_POLL_MOUSE` = 0x204
Requires `CAP_INPUT`.
```
rdi: out (*mut MouseEvent)
→   1 if event written, 0 if queue empty, or negative error
```

### `SYS_SURFACE_CREATE` = 0x210
```
→   surface_id (u32), or negative error
```

### `SYS_SURFACE_DESTROY` = 0x211
```
rdi: surface_id (u32)
→   0, or negative error
```

### `SYS_SURFACE_ATTACH` = 0x212
```
rdi: surface_id (u32)
rsi: pixels (*const u8)
rdx: width (u32)
r10: height (u32)
r8:  stride (u32, bytes per row)
→   0, or negative error
```

### `SYS_SURFACE_COMMIT` = 0x213
```
rdi: surface_id (u32)
rsi: dst_x (u32)
rdx: dst_y (u32)
→   0, or negative error
```

### `SYS_SCREEN_SIZE` = 0x214
```
rdi: out_w (*mut u32)
rsi: out_h (*mut u32)
→   0, or negative error
```

### `SYS_FB_BLIT` = 0x215
```
rdi: dst_x (u32)
rsi: dst_y (u32)
rdx: w (u32)
r10: h (u32)
r8:  stride (u32)
r9:  pixels (*const u8)
→   0, or negative error
```

### `SYS_CLAIM_COMPOSITOR` = 0x216
Requires `CAP_COMPOSITOR`. First caller wins.
```
→   0 on success, SYSERR_PERM if already claimed
```

### `SYS_COMPOSITE_ALL` = 0x217
Requires `CAP_COMPOSITOR`. Composites all surfaces in z-order and flushes to hardware.
```
→   0 on success, SYSERR_PERM if caller is not the compositor
```

### `SYS_GET_COMPOSITOR_PID` = 0x218
```
→   compositor pid (u32), or SYSERR_NOENT if none registered
```

### `SYS_SURFACE_SET_Z` = 0x219
```
rdi: surface_id (u32)
rsi: z (u8, lower = further back)
→   0, or negative error
```

### `SYS_SHM_CREATE` = 0x21A
Requires `CAP_SHM`.
```
rdi: size (u64, bytes)
→   (shm_id << 32 | va_low32) packed, or negative error
```

### `SYS_SHM_DESTROY` = 0x21B
Requires `CAP_SHM`.
```
rdi: shm_id (u32)
→   0, or negative error
```

### `SYS_MAP_FRAMEBUFFER` = 0x21C
Only callable after `SYS_CLAIM_COMPOSITOR`.
```
rdi: out_ptr (*mut u64)
rsi: out_w   (*mut u32)
rdx: out_h   (*mut u32)
r10: out_stride (*mut u32)
→   0, or negative error
```

---

## Process — 0x300

### `SYS_SPAWN` = 0x301
```
rdi: program_id (u32)
rsi: cap_mask (u64)   [0 = inherit all parent caps]
→   new pid (u32), or negative error
```
Child caps = `parent_caps & cap_mask`. Child IFC label = parent's label.

### `SYS_GETPID` = 0x302
```
→   pid (u32)
```

### `SYS_WAITPID` = 0x303
```
rdi: pid (u32)       [u32::MAX = any child]
rsi: status (*mut i32)
rdx: options (u32)   [WNOHANG=1]
→   pid of reaped process, 0 if WNOHANG and none, or negative error
```

### `SYS_GET_PROC_INFO` = 0x304
Requires `CAP_PROC_INFO`.
```
rdi: buf (*mut ProcInfo)
rsi: capacity (u32)
→   count filled, or negative error
```

---

## IPC — 0x320

### `SYS_IPC_SEND` = 0x320
Requires `CAP_IPC_SEND`. IFC flow check: `can_flow(sender.label, receiver.label)`.
```
rdi: target_pid (u32)
rsi: msg (*const RwmMsg)   [64 bytes, cache-line aligned]
rdx: flags (u32)
→   0, or negative error
```

### `SYS_IPC_RECV` = 0x321
Requires `CAP_IPC_RECV`.
```
rdi: out (*mut RwmMsg)
rsi: flags (u32)   [IPC_NONBLOCK=1]
→   0 on success, SYSERR_AGAIN if queue empty and NONBLOCK set
```

---

## Debug — 0x400

### `SYS_HW_BP_SET` = 0x400
```
rdi: slot (u64, 0–3)
rsi: addr (u64)
rdx: type (u64)   [0=exec, 1=write, 3=rw]
r10: len  (u64)   [0=1B, 1=2B, 3=4B, 2=8B]
→   0, or negative error
```

### `SYS_HW_BP_CLEAR` = 0x401
```
rdi: slot (u64)   [0xFF = clear all]
→   0
```

### `SYS_HW_BP_QUERY` = 0x402
```
rdi: out (*mut HwBpInfo, 64 bytes)
→   0, or negative error
```

---

## Performance — 0x410

### `SYS_PERF_OPEN` = 0x410
```
rdi: event_id (u64)
→   handle (u64), or negative error
```

### `SYS_PERF_READ` = 0x411
```
rdi: handle (u64)
rsi: out (*mut u64)
→   0, or negative error
```

### `SYS_PERF_CLOSE` = 0x412
```
rdi: handle (u64)
→   0
```

---

## Scheduler — 0x420

### `SYS_SET_NICE` = 0x420
```
rdi: nice (i64, -20..+19)
→   0, or SYSERR_INVAL
```

### `SYS_GETTIME` = 0x421
```
rdi: out (*mut u64, optional)
→   packed RTC: bits[55:40]=year [39:32]=month [31:24]=day [23:16]=hour [15:8]=min [7:0]=sec
```

---

## Memory — 0x430

### `SYS_MMAP` = 0x430
```
rdi: size (u64, bytes, page-aligned)
rsi: prot (u32)   [PROT_READ=1, PROT_WRITE=2, PROT_EXEC=4]
→   va (u64), or negative error
```

### `SYS_MUNMAP` = 0x431
```
rdi: va (u64)
rsi: pages (u64)
→   0, or negative error
```

---

## Capability — 0x500

### `SYS_CAP_GRANT` = 0x500
Requires `CAP_GRANT`.
```
rdi: target_pid (u32)
rsi: cap_bits (u64)
→   0, or negative error
```

### `SYS_CAP_REVOKE` = 0x501
Requires `CAP_GRANT`.
```
rdi: target_pid (u32)
rsi: cap_bits (u64)
→   0, or negative error
```

### `SYS_CAP_QUERY` = 0x502
```
→   cap_bits (u64) for calling process
```

---

## Journal — 0x510

### `SYS_JOURNAL_WRITE` = 0x510
Requires `CAP_JOURNAL`. Overwrites the 4 KiB Cogman restart journal.
```
rdi: ptr (*const u8)
rsi: len (usize, max 4096)
→   0, or negative error
```

### `SYS_JOURNAL_READ` = 0x511
Requires `CAP_JOURNAL`.
```
rdi: ptr (*mut u8)
rsi: cap (usize)
→   bytes written, or negative error
```

---

## Information Flow Control — 0x520

### `SYS_IFLOW_GET` = 0x520
```
rdi: pid (u32)
rsi: out_secrecy   (*mut u64)
rdx: out_integrity (*mut u64)
→   0, or SYSERR_NOENT
```

### `SYS_IFLOW_TAINT` = 0x521
Raise own secrecy / lower own integrity. No capability required (restriction only).
```
rdi: add_secrecy     (u64, tag bits to set)
rsi: remove_integrity (u64, tag bits to clear)
→   0
```

### `SYS_IFLOW_DECLASSIFY` = 0x522
Requires `CAP_DECLASSIFY`.
```
rdi: remove_secrecy (u64, tag bits to clear from own label)
→   0, or SYSERR_PERM
```

### `SYS_IFLOW_ENDORSE` = 0x523
Requires `CAP_ENDORSE`.
```
rdi: target_pid    (u32)
rsi: add_integrity (u64, tag bits to set on target)
→   0, or SYSERR_PERM / SYSERR_NOENT
```

---

## IFC Tag Bits

### Secrecy (`secrecy` field)

| Bit | Constant | Meaning |
|-----|----------|---------|
| 0 | `CREDENTIAL` | Password / key material |
| 1 | `SESSION` | Per-session state |
| 2 | `NETWORK` | Untrusted network-origin data |
| 3 | `FILE` | Persistent storage data |
| 4 | `DEBUG` | Kernel trace / debug output |

### Integrity (`integrity` field)

| Bit | Constant | Meaning |
|-----|----------|---------|
| 0 | `KERNEL` | Kernel-generated data |
| 1 | `COGMAN` | Verified by Cogman |
| 2 | `SIGNED` | Cryptographically signed |

---

## Capability Bit Reference

| Bit | Constant | Controlling syscall(s) |
|-----|----------|----------------------|
| 0  | `SPAWN`       | `SYS_SPAWN` |
| 1  | `REBOOT`      | `SYS_REBOOT` |
| 2  | `DISPLAY`     | `SYS_FB_*`, `SYS_SURFACE_*` |
| 3  | `INPUT`       | `SYS_POLL_INPUT`, `SYS_POLL_MOUSE` |
| 4  | `IPC_SEND`    | `SYS_IPC_SEND` |
| 5  | `IPC_RECV`    | `SYS_IPC_RECV` |
| 6  | `FS_READ`     | `SYS_OPEN` (O_RDONLY), `SYS_READ` |
| 7  | `FS_WRITE`    | `SYS_OPEN` (O_WRONLY/O_CREAT), `SYS_WRITE` to file |
| 8  | `PERF`        | `SYS_PERF_*` |
| 9  | `HW_BP`       | `SYS_HW_BP_*` |
| 10 | `COMPOSITOR`  | `SYS_CLAIM_COMPOSITOR`, `SYS_COMPOSITE_ALL` |
| 11 | `GRANT`       | `SYS_CAP_GRANT`, `SYS_CAP_REVOKE` |
| 12 | `PROC_INFO`   | `SYS_GET_PROC_INFO` |
| 13 | `JOURNAL`     | `SYS_JOURNAL_WRITE`, `SYS_JOURNAL_READ` |
| 14 | `SCHED`       | `SYS_SET_NICE` |
| 15 | `KILL`        | Reserved |
| 16 | `SHM`         | `SYS_SHM_CREATE`, `SYS_SHM_DESTROY` |
| 17 | `DECLASSIFY`  | `SYS_IFLOW_DECLASSIFY` |
| 18 | `ENDORSE`     | `SYS_IFLOW_ENDORSE` |
