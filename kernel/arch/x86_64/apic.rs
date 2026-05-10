//! Local APIC driver — timer-driven preemption.
//!
//! Implements a periodic LAPIC timer at vector 0x20 (IRQ0).
//! QEMU default APIC bus frequency ~1GHz. Divide-by-16 → ~62.5MHz tick.
//! Initial count 0x2000000 ≈ 33ms interval (≈30 Hz). Real HW needs TSC calibration.

/// MMIO base address of the Local APIC (default: 0xFEE0_0000, hardwired on Intel/AMD).
static mut APIC_BASE: u64 = 0xFEE0_0000;

// APIC register offsets from base.
const APIC_SVR: u32 = 0x0F0;   // Spurious-Interrupt Vector Register
const APIC_EOI: u32 = 0x0B0;   // End-of-Interrupt
const APIC_LVT_TIMER: u32 = 0x320; // LVT Timer
const APIC_TIMER_INIT: u32 = 0x380; // Initial Count
const APIC_TIMER_CCR: u32 = 0x390;  // Current Count (read-only; unused here)
const APIC_TIMER_DCR: u32 = 0x3E0;  // Divide Configuration

// LVT Timer bits.
const LVT_TIMER_PERIODIC: u32 = 1 << 17;  // Bit 17: periodic mode
const LVT_TIMER_VECTOR: u32 = 0x20;       // Vector 0x20

// SVR bits.
const SVR_ENABLE: u32 = 1 << 8;           // Bit 8: APIC enable
const SVR_SPURIOUS_VEC: u32 = 0xFF;       // Spurious vector

// Divide-by-16 encoding.
const DCR_DIV16: u32 = 0x3;

// Initial count giving ~30 Hz on QEMU (bus ~1GHz / 16 / 0x200_0000 ≈ 1.86 Hz — use smaller).
// At 1GHz bus, divide by 16 → 62.5 MHz. 0x200_0000 = 33_554_432 → ~0.54 s.
// Use 0x200_000 (= 2_097_152) → ~33 ms, ~30 Hz. Good for preemption.
const TIMER_INIT_COUNT: u32 = 0x200_000;

// PTE flags for MMIO mapping: Present | Writable | CacheDisable (bit 4) | WriteThrough (bit 3).
// Note: EntryFlags strips unknown bits, so we use raw u64 here.
const MMIO_FLAGS: u64 = (1 << 0) | (1 << 1) | (1 << 3) | (1 << 4); // P | W | PWT | PCD

/// Read a 32-bit APIC register at `offset` bytes from APIC base.
#[inline(always)]
unsafe fn apic_read(offset: u32) -> u32 {
    let addr = (APIC_BASE + offset as u64) as *const u32;
    core::ptr::read_volatile(addr)
}

/// Write a 32-bit value to an APIC register at `offset` bytes from APIC base.
#[inline(always)]
unsafe fn apic_write(offset: u32, val: u32) {
    let addr = (APIC_BASE + offset as u64) as *mut u32;
    core::ptr::write_volatile(addr, val);
}

/// Initialize the Local APIC and start the periodic timer at vector 0x20.
///
/// Must be called after paging is initialized (APIC MMIO at 0xFEE0_0000 is outside the
/// 8MB kernel identity map and must be explicitly mapped here).
pub fn init() {
    unsafe {
        // 1. Read IA32_APIC_BASE MSR (0x1B) to confirm base address.
        //    On real HW the address may differ; we read it and use the page-aligned value.
        let apic_base_msr = read_apic_base_msr();
        let apic_base = apic_base_msr & 0xFFFF_F000; // mask to 4K boundary
        APIC_BASE = if apic_base != 0 { apic_base } else { 0xFEE0_0000 };

        // 2. Map the APIC MMIO page into the kernel address space.
        //    The kernel identity map covers 0x10_0000..0x90_0000 (8MB). 0xFEE0_0000 is beyond that.
        //    Use map_page_into_space with the kernel CR3 and MMIO flags (Present|W|PWT|PCD).
        let kernel_cr3 = crate::memory::paging::get_kernel_cr3();
        let ok = crate::memory::paging::map_page_into_space(
            kernel_cr3,
            APIC_BASE,
            APIC_BASE,
            MMIO_FLAGS,
        );
        if !ok {
            crate::arch::serial::write_str("[APIC] WARN: failed to map APIC MMIO\r\n");
            // Continue anyway — if already mapped (e.g. identity-mapped by firmware) it may work.
        }

        // Flush TLB for the newly mapped page.
        crate::memory::paging::flush_address(crate::memory::paging::VirtAddr::new(APIC_BASE));

        // 3. Enable APIC: set bit 8 in SVR, spurious vector = 0xFF.
        apic_write(APIC_SVR, SVR_ENABLE | SVR_SPURIOUS_VEC);

        // 4. Configure LVT Timer: vector=0x20, periodic mode (bit 17), not masked.
        apic_write(APIC_LVT_TIMER, LVT_TIMER_VECTOR | LVT_TIMER_PERIODIC);

        // 5. Set Divide Configuration: divide by 16.
        apic_write(APIC_TIMER_DCR, DCR_DIV16);

        // 6. Set Initial Count to start the timer.
        apic_write(APIC_TIMER_INIT, TIMER_INIT_COUNT);

        crate::arch::serial::write_str("[APIC] Local APIC timer initialized\r\n");
    }
}

/// Send End-of-Interrupt to the Local APIC. Must be called from the IRQ0 handler before returning.
#[inline]
pub fn eoi() {
    unsafe {
        apic_write(APIC_EOI, 0);
    }
}

/// Return the current APIC MMIO base address.
#[inline]
pub fn apic_base() -> u64 {
    unsafe { APIC_BASE }
}

/// Read IA32_APIC_BASE MSR (0x1B).
#[inline]
unsafe fn read_apic_base_msr() -> u64 {
    let lo: u32;
    let hi: u32;
    core::arch::asm!(
        "rdmsr",
        in("ecx") 0x1Bu32,
        out("eax") lo,
        out("edx") hi,
        options(nostack, preserves_flags)
    );
    (hi as u64) << 32 | (lo as u64)
}
