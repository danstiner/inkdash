//! The app descriptor in the image header, which the bootloader and `EspOta` read.
//!
//! ESP-IDF's own is weak and takes its version from its build; this one takes it from the
//! firmware's build.rs (the crate version, the commit and a dirty mark), so a new commit
//! rebuilds this crate and not ESP-IDF. espflash fills in the elf's SHA-256 when it makes the
//! image (the saved image's field equals the elf's `shasum -a 256`).

use core::ffi::c_char;

use esp_idf_svc::sys;

/// `s` as a NUL-padded C string field of `N` bytes.
const fn text<const N: usize>(s: &str) -> [c_char; N] {
    let bytes = s.as_bytes();
    assert!(bytes.len() < N, "text too long for its field");
    let mut out = [0; N];
    let mut i = 0;
    while i < bytes.len() {
        out[i] = bytes[i] as c_char;
        i += 1;
    }
    out
}

/// "v<major>.<minor>.<patch>" of the ESP-IDF this is built with, as the C descriptor has it.
const fn idf_version() -> [c_char; 32] {
    let mut out = [0; 32];
    let mut at = 0;
    out[at] = b'v' as c_char;
    at += 1;
    let parts = [
        sys::ESP_IDF_VERSION_MAJOR,
        sys::ESP_IDF_VERSION_MINOR,
        sys::ESP_IDF_VERSION_PATCH,
    ];
    let mut part = 0;
    while part < parts.len() {
        if part > 0 {
            out[at] = b'.' as c_char;
            at += 1;
        }
        let n = parts[part];
        let mut digits = 1;
        let mut scale = 10;
        while n >= scale {
            digits += 1;
            scale *= 10;
        }
        let mut d = digits;
        let mut rest = n;
        while d > 0 {
            out[at + d as usize - 1] = (b'0' + (rest % 10) as u8) as c_char;
            rest /= 10;
            d -= 1;
        }
        at += digits as usize;
        part += 1;
    }
    out
}

#[allow(non_upper_case_globals)]
#[used]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".rodata_desc")]
pub static esp_app_desc: sys::esp_app_desc_t = sys::esp_app_desc_t {
    magic_word: sys::ESP_APP_DESC_MAGIC_WORD,
    secure_version: 0,
    reserv1: [0; 2],
    version: text(env!("INKDASH_VERSION")),
    project_name: text("inkdash"),
    time: [0; 16],
    date: [0; 16],
    idf_ver: idf_version(),
    app_elf_sha256: [0; 32],
    min_efuse_blk_rev_full: sys::CONFIG_ESP_EFUSE_BLOCK_REV_MIN_FULL as u16,
    max_efuse_blk_rev_full: sys::CONFIG_ESP_EFUSE_BLOCK_REV_MAX_FULL as u16,
    mmu_page_size: sys::CONFIG_MMU_PAGE_SIZE.ilog2() as u8,
    spi_flash_mode: sys::CONFIG_ESPTOOLPY_FLASHMODE_VAL as u8,
    reserv3: [0; 2],
    reserv2: [0; 18],
};
