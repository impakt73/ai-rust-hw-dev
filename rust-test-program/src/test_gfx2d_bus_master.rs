#![no_std]
#![no_main]

mod common;

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use riscv_rt::entry;
use riscv_shared::bus::{gfx2d_bus_master_addr, SRAM_BASE};

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    common::default_panic_handler(info)
}

const TARGET_A: u32 = SRAM_BASE + 0x100;
const TARGET_B: u32 = SRAM_BASE + 0x104;
const ORIGINAL_A: u32 = 0x1234_5678;
const ORIGINAL_B: u32 = 0xA5A5_5A5A;
const POLL_LIMIT: usize = 100_000;

fn read_word(addr: u32) -> u32 {
    unsafe { read_volatile(addr as *const u32) }
}

fn write_word(addr: u32, value: u32) {
    unsafe { write_volatile(addr as *mut u32, value) };
}

fn fail() -> ! {
    common::write_tohost(common::FAILURE_CODE)
}

fn wait_for_master_completion() {
    let reg_addr = gfx2d_bus_master_addr();
    for _ in 0..POLL_LIMIT {
        if read_word(reg_addr) == 0 {
            return;
        }
    }
    fail();
}

fn trigger_and_verify(target: u32, original: u32) {
    write_word(target, original);
    if read_word(target) != original {
        fail();
    }

    write_word(gfx2d_bus_master_addr(), target);
    wait_for_master_completion();

    if read_word(target) != !original {
        fail();
    }
}

#[entry]
fn main() -> ! {
    let master_reg = gfx2d_bus_master_addr();

    if read_word(master_reg) != 0 {
        fail();
    }

    trigger_and_verify(TARGET_A, ORIGINAL_A);

    // Confirm the trigger is one-shot: overwriting the target after completion
    // must not be clobbered again while the register remains zero.
    write_word(TARGET_A, ORIGINAL_A);
    for _ in 0..1000 {
        if read_word(master_reg) != 0 {
            fail();
        }
    }
    if read_word(TARGET_A) != ORIGINAL_A {
        fail();
    }

    // Re-arm the register with a second address to confirm it can trigger again.
    trigger_and_verify(TARGET_B, ORIGINAL_B);

    common::write_tohost(common::SUCCESS_CODE)
}
