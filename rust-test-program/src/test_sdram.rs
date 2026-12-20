#![no_std]
#![no_main]

mod common;

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use riscv_rt::entry;
use riscv_shared::bus::{ICEPI_ZERO_SDRAM_BASE, ICEPI_ZERO_SDRAM_END};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    common::write_tohost(common::PANIC_CODE)
}

const BOUNDARY_OFFSETS: [u32; 8] = [
    0x0000_0000, // bank 0, row 0, first word column
    0x0000_03FC, // bank 0, row 0, last word column
    0x0000_0400, // bank 0, row 1, first word column (row boundary)
    0x007F_FFFC, // bank 0, row 8191, last word column
    0x0080_0000, // bank 1, row 0, first word column (bank boundary)
    0x0100_0000, // bank 2, row 0, first word column
    0x0180_0000, // bank 3, row 0, first word column
    0x01FF_FFFC, // bank 3, row 8191, last word column (top of 32 MiB)
];

const BANK_COUNT: u32 = 4;
const ROW_COUNT: u32 = 8192;
const BANK_STRIDE: u32 = 0x0080_0000;
const ROW_STRIDE: u32 = 0x0000_0400;
const LAST_WORD_COL_OFFSET: u32 = 255 * 4;

#[inline(never)]
fn fail() -> ! {
    common::write_tohost(common::PANIC_CODE)
}

fn write_word(addr: u32, value: u32) {
    unsafe {
        write_volatile(addr as *mut u32, value);
    }
}

fn read_word(addr: u32) -> u32 {
    unsafe { read_volatile(addr as *const u32) }
}

fn write_halfword(addr: u32, value: u16) {
    unsafe {
        write_volatile(addr as *mut u16, value);
    }
}

fn read_halfword(addr: u32) -> u16 {
    unsafe { read_volatile(addr as *const u16) }
}

fn write_byte(addr: u32, value: u8) {
    unsafe {
        write_volatile(addr as *mut u8, value);
    }
}

fn read_byte(addr: u32) -> u8 {
    unsafe { read_volatile(addr as *const u8) }
}

fn expect_word(addr: u32, expected: u32) {
    if read_word(addr) != expected {
        fail();
    }
}

fn expect_halfword(addr: u32, expected: u16) {
    if read_halfword(addr) != expected {
        fail();
    }
}

fn expect_byte(addr: u32, expected: u8) {
    if read_byte(addr) != expected {
        fail();
    }
}

fn test_boundaries(base: u32) {
    for pass in 0..2u32 {
        let pass_salt = pass.wrapping_mul(0x1111_1111);
        for &offset in BOUNDARY_OFFSETS.iter() {
            let addr = base + offset;
            write_word(addr, addr ^ 0xA5A5_5A5A ^ pass_salt);
        }
        for &offset in BOUNDARY_OFFSETS.iter() {
            let addr = base + offset;
            expect_word(addr, addr ^ 0xA5A5_5A5A ^ pass_salt);
        }
    }
}

fn test_walking_bits(addr: u32) {
    for bit in 0..32u32 {
        let one = 1u32 << bit;
        write_word(addr, one);
        expect_word(addr, one);

        let zero = !one;
        write_word(addr, zero);
        expect_word(addr, zero);
    }
}

fn test_byte_rmw(base: u32) {
    let addr = base + 0x100;
    write_word(addr, 0x1122_3344);

    write_byte(addr, 0xAA);
    expect_word(addr, 0x1122_33AA);
    write_byte(addr + 1, 0xBB);
    expect_word(addr, 0x1122_BBAA);
    write_byte(addr + 2, 0xCC);
    expect_word(addr, 0x11CC_BBAA);
    write_byte(addr + 3, 0xDD);
    expect_word(addr, 0xDDCC_BBAA);

    expect_byte(addr, 0xAA);
    expect_byte(addr + 1, 0xBB);
    expect_byte(addr + 2, 0xCC);
    expect_byte(addr + 3, 0xDD);
}

fn test_halfword_rmw(base: u32) {
    let addr = base + 0x104;
    write_word(addr, 0x1234_5678);
    expect_halfword(addr, 0x5678);
    expect_halfword(addr + 2, 0x1234);

    write_halfword(addr, 0xABCD);
    expect_word(addr, 0x1234_ABCD);
    expect_halfword(addr, 0xABCD);
    expect_halfword(addr + 2, 0x1234);

    write_halfword(addr + 2, 0x5678);
    expect_word(addr, 0x5678_ABCD);
    expect_halfword(addr, 0xABCD);
    expect_halfword(addr + 2, 0x5678);
}

fn row_bank_pattern(bank: u32, row: u32) -> u32 {
    0xA5A5_5A5A ^ (bank << 24) ^ (row << 8)
}

fn test_row_bank_sweep(base: u32) {
    for bank in 0..BANK_COUNT {
        for row in 0..ROW_COUNT {
            let addr0 = base + bank * BANK_STRIDE + row * ROW_STRIDE;
            let addr255 = addr0 + LAST_WORD_COL_OFFSET;
            let pattern0 = row_bank_pattern(bank, row);

            write_word(addr0, pattern0);
            write_word(addr255, !pattern0);
        }
    }

    for bank in 0..BANK_COUNT {
        for row in 0..ROW_COUNT {
            let addr0 = base + bank * BANK_STRIDE + row * ROW_STRIDE;
            let addr255 = addr0 + LAST_WORD_COL_OFFSET;
            let pattern0 = row_bank_pattern(bank, row);

            expect_word(addr0, pattern0);
            expect_word(addr255, !pattern0);
        }
    }
}

#[entry]
fn main() -> ! {
    let base = ICEPI_ZERO_SDRAM_BASE;
    let top_word_addr = ICEPI_ZERO_SDRAM_END - 3;
    if base + 0x01FF_FFFC != top_word_addr {
        fail();
    }

    test_boundaries(base);
    test_walking_bits(base + 0x20);
    test_byte_rmw(base);
    test_halfword_rmw(base);
    test_row_bank_sweep(base);

    common::write_tohost(common::SUCCESS_CODE);
}
