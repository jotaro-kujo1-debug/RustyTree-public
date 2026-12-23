#![no_std]

use nk_ntabi::NtStatus;

pub const CP_ACP: u32 = 0;
pub const CP_OEMCP: u32 = 1;
pub const CP_437: u32 = 437;
pub const CP_1252: u32 = 1252;
pub const CP_UTF8: u32 = 65001;

/// Windows-1252 `0x80..=0x9F` to Unicode BMP mapping table.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021,
    0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F,
    0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

/// CP437 (OEM US) `0x80..=0xFF` to Unicode BMP mapping table.
const CP437_HIGH: [u16; 128] = [
    0x00C7, 0x00FC, 0x00E9, 0x00E2, 0x00E4, 0x00E0, 0x00E5, 0x00E7,
    0x00EA, 0x00EB, 0x00E8, 0x00EF, 0x00EE, 0x00EC, 0x00C4, 0x00C5,
    0x00C9, 0x00E6, 0x00C6, 0x00F4, 0x00F6, 0x00F2, 0x00FB, 0x00F9,
    0x00FF, 0x00D6, 0x00DC, 0x00A2, 0x00A3, 0x00A5, 0x20A7, 0x0192,
    0x00E1, 0x00ED, 0x00F3, 0x00FA, 0x00F1, 0x00D1, 0x00AA, 0x00BA,
    0x00BF, 0x2310, 0x00AC, 0x00BD, 0x00BC, 0x00A1, 0x00AB, 0x00BB,
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556,
    0x2555, 0x2563, 0x2551, 0x2557, 0x255D, 0x255C, 0x255B, 0x2510,
    0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C, 0x255E, 0x255F,
    0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x2567,
    0x2568, 0x2564, 0x2565, 0x2559, 0x2558, 0x2552, 0x2553, 0x256B,
    0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580,
    0x03B1, 0x00DF, 0x0393, 0x03C0, 0x03A3, 0x03C3, 0x00B5, 0x03C4,
    0x03A6, 0x0398, 0x03A9, 0x03B4, 0x221E, 0x03C6, 0x03B5, 0x2229,
    0x2261, 0x00B1, 0x2265, 0x2264, 0x2320, 0x2321, 0x00F7, 0x2248,
    0x00B0, 0x2219, 0x00B7, 0x221A, 0x207F, 0x00B2, 0x25A0, 0x00A0,
];

/// Converts a single UTF-16 BMP code unit to uppercase per Windows `l_intl.nls` rules.
#[inline]
pub const fn nls_upcase_char(ch: u16) -> u16 {
    // ASCII 'a'..='z'
    if ch >= 0x0061 && ch <= 0x007A {
        return ch - 0x20;
    }
    // Latin-1 Supplement lowercase (excluding 0x00D7 multiplication & 0x00DF sharp s)
    if (ch >= 0x00E0 && ch <= 0x00F6) || (ch >= 0x00F8 && ch <= 0x00FE) {
        return ch - 0x20;
    }
    if ch == 0x00FF {
        return 0x0178; // 'ÿ' -> 'Ÿ'
    }
    // Latin Extended-A alternating pairs (0x0101..=0x0137 odd -> even)
    if ch >= 0x0101 && ch <= 0x0137 && (ch & 1) == 1 {
        return ch - 1;
    }
    // Cyrillic 'а'..='я' (0x0430..=0x044F) -> 'А'..='Я'
    if ch >= 0x0430 && ch <= 0x044F {
        return ch - 0x20;
    }
    // Greek 'α'..='ω' (0x03B1..=0x03C9, excluding 0x03C2 final sigma)
    if ch >= 0x03B1 && ch <= 0x03C9 {
        if ch == 0x03C2 {
            return 0x03A3;
        }
        return ch - 0x20;
    }
    ch
}

/// Converts a single UTF-16 BMP code unit to lowercase.
#[inline]
pub const fn nls_downcase_char(ch: u16) -> u16 {
    if ch >= 0x0041 && ch <= 0x005A {
        return ch + 0x20;
    }
    if (ch >= 0x00C0 && ch <= 0x00D6) || (ch >= 0x00D8 && ch <= 0x00DE) {
        return ch + 0x20;
    }
    if ch == 0x0178 {
        return 0x00FF;
    }
    if ch >= 0x0410 && ch <= 0x042F {
        return ch + 0x20;
    }
    ch
}

/// Lexicographical comparison of two UTF-16 slices (`<0`, `0`, `>0`), optionally case-folded.
pub fn nls_compare_utf16(a: &[u16], b: &[u16], case_insensitive: bool) -> i32 {
    let min_len = if a.len() < b.len() { a.len() } else { b.len() };
    let mut i = 0usize;
    while i < min_len {
        let ca = if case_insensitive {
            nls_upcase_char(a[i])
        } else {
            a[i]
        };
        let cb = if case_insensitive {
            nls_upcase_char(b[i])
        } else {
            b[i]
        };
        if ca < cb {
            return -1;
        }
        if ca > cb {
            return 1;
        }
        i += 1;
    }
    if a.len() < b.len() {
        -1
    } else if a.len() > b.len() {
        1
    } else {
        0
    }
}

/// Decodes Windows-1252 (ANSI) bytes into `out_utf16`, returning number of `u16` code units written.
pub fn ansi_to_utf16(ansi: &[u8], out_utf16: &mut [u16]) -> Result<usize, NtStatus> {
    if ansi.len() > out_utf16.len() {
        return Err(NtStatus::STATUS_BUFFER_TOO_SMALL);
    }
    for (i, &b) in ansi.iter().enumerate() {
        out_utf16[i] = if b >= 0x80 && b <= 0x9F {
            CP1252_HIGH[(b - 0x80) as usize]
        } else {
            u16::from(b)
        };
    }
    Ok(ansi.len())
}

/// Encodes UTF-16 code units into Windows-1252 (ANSI) bytes (unmappable chars become `b'?'`).
pub fn utf16_to_ansi(utf16: &[u16], out_ansi: &mut [u8]) -> Result<usize, NtStatus> {
    if utf16.len() > out_ansi.len() {
        return Err(NtStatus::STATUS_BUFFER_TOO_SMALL);
    }
    for (i, &ch) in utf16.iter().enumerate() {
        if ch <= 0x7F || (ch >= 0xA0 && ch <= 0xFF) {
            out_ansi[i] = ch as u8;
        } else if let Some(idx) = CP1252_HIGH.iter().position(|&c| c == ch) {
            out_ansi[i] = 0x80 + (idx as u8);
        } else {
            out_ansi[i] = b'?';
        }
    }
    Ok(utf16.len())
}

/// Decodes CP437 (OEM) bytes into `out_utf16`, returning number of `u16` code units written.
pub fn oem_to_utf16(oem: &[u8], out_utf16: &mut [u16]) -> Result<usize, NtStatus> {
    if oem.len() > out_utf16.len() {
        return Err(NtStatus::STATUS_BUFFER_TOO_SMALL);
    }
    for (i, &b) in oem.iter().enumerate() {
        out_utf16[i] = if b < 0x80 {
            u16::from(b)
        } else {
            CP437_HIGH[(b - 0x80) as usize]
        };
    }
    Ok(oem.len())
}

/// Encodes UTF-16 code units into CP437 (OEM) bytes.
pub fn utf16_to_oem(utf16: &[u16], out_oem: &mut [u8]) -> Result<usize, NtStatus> {
    if utf16.len() > out_oem.len() {
        return Err(NtStatus::STATUS_BUFFER_TOO_SMALL);
    }
    for (i, &ch) in utf16.iter().enumerate() {
        if ch < 0x80 {
            out_oem[i] = ch as u8;
        } else if let Some(idx) = CP437_HIGH.iter().position(|&c| c == ch) {
            out_oem[i] = 0x80 + (idx as u8);
        } else {
            out_oem[i] = b'?';
        }
    }
    Ok(utf16.len())
}

