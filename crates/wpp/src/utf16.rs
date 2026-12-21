// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

//! Stack-allocated UTF-16LE counted string buffer for WPP `ItemPWString`
//! serialization.

use core::{
    mem::{self, MaybeUninit},
    ptr,
    slice,
};

use crate::etw::BorrowedDescriptor;

/// Maximum number of UTF-16 code units representable by a WPP `ItemPWString`
/// (`32_767` code units = `65_534` bytes, the largest even `u16` byte length).
pub const MAX_UTF16_UNITS: usize = (u16::MAX as usize) / 2;

/// Contiguous stack-allocated `[byte_len_le: u16, utf16_units...]` buffer for
/// single-descriptor WPP `ItemPWString` serialization.
///
/// Unused trailing slots remain uninitialized (`MaybeUninit<u16>`), avoiding
/// zero-initialization overhead for short strings.
#[repr(C)]
pub struct PrefixedUtf16<const N: usize> {
    byte_len_le: u16,
    units: [MaybeUninit<u16>; N],
}

impl PrefixedUtf16<2> {
    /// Encodes a single Rust [`char`] into a 6-byte stack-allocated counted
    /// UTF-16LE buffer.
    #[inline]
    pub fn from_char(value: char) -> Self {
        let mut tmp = [0u16; 2];
        let encoded = value.encode_utf16(&mut tmp);
        let mut units = [const { MaybeUninit::uninit() }; 2];
        units[0].write(encoded[0].to_le());
        if encoded.len() == 2 {
            units[1].write(encoded[1].to_le());
        }
        Self {
            byte_len_le: ((encoded.len() * 2) as u16).to_le(),
            units,
        }
    }
}

impl<const N: usize> PrefixedUtf16<N> {
    /// Encodes as many whole Unicode scalar values from `s` as fit in `N`
    /// UTF-16 code units without allocating on the heap (`N <=
    /// MAX_UTF16_UNITS`, enforced at compile time).
    ///
    /// Never splits a UTF-16 surrogate pair.
    #[inline]
    pub fn encode_str(s: &str) -> Self {
        const {
            assert!(
                N <= MAX_UTF16_UNITS,
                "PrefixedUtf16 capacity exceeds ItemPWString 32,767 code-unit limit"
            );
        }
        let mut out = Self {
            byte_len_le: 0,
            units: [const { MaybeUninit::uninit() }; N],
        };
        let written = encode_utf16_le(s, &mut out.units);
        out.byte_len_le = ((written * 2) as u16).to_le();
        out
    }

    /// Returns the initialized wire bytes `[byte_len_le, utf16_le_payload...]`.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        const {
            assert!(mem::offset_of!(Self, units) == mem::size_of::<u16>());
        }
        let byte_len = usize::from(u16::from_le(self.byte_len_le));
        // SAFETY: `#[repr(C)]` lays out `byte_len_le` (align 2, size 2)
        // immediately before `units` (align 2) with zero inter-field padding.
        // Every constructor initializes `units[..byte_len / 2]` and guarantees
        // `byte_len <= 2 * N`.
        unsafe { slice::from_raw_parts(ptr::from_ref(self).cast::<u8>(), 2 + byte_len) }
    }

    #[inline]
    pub(crate) fn descriptors(&self) -> [BorrowedDescriptor<'_>; 1] {
        [BorrowedDescriptor::new(self.as_bytes())]
    }
}

/// Non-generic single-pass UTF-8 -> UTF-16LE encoder.
///
/// Writes as many whole `char`s from `s` as fit into `dst` (in little-endian
/// `u16` representation) and returns the number of code units written.
fn encode_utf16_le(s: &str, dst: &mut [MaybeUninit<u16>]) -> usize {
    if dst.is_empty() || s.is_empty() {
        return 0;
    }

    // Bounded ASCII fast path: inspecting at most `dst.len()` bytes avoids
    // scanning the full tail of long strings on truncating paths.
    let bytes = s.as_bytes();
    let n = bytes.len().min(dst.len());
    if bytes[..n].is_ascii() {
        for (slot, &b) in dst.iter_mut().zip(&bytes[..n]) {
            slot.write(u16::from(b).to_le());
        }
        return n;
    }

    let mut written = 0;
    let mut tmp = [0u16; 2];
    for ch in s.chars() {
        let encoded = ch.encode_utf16(&mut tmp);
        if written + encoded.len() > dst.len() {
            return written;
        }
        dst[written].write(encoded[0].to_le());
        if encoded.len() == 2 {
            dst[written + 1].write(encoded[1].to_le());
        }
        written += encoded.len();
    }

    written
}

/// Computes the clamped UTF-16 unit count for a native `&[u16]` slice,
/// avoiding splitting a surrogate pair at [`MAX_UTF16_UNITS`].
#[inline]
pub(crate) fn clamped_utf16_unit_len(units: &[u16]) -> usize {
    if units.len() <= MAX_UTF16_UNITS {
        return units.len();
    }
    // High surrogate range: 0xD800..=0xDBFF
    if (0xD800..=0xDBFF).contains(&units[MAX_UTF16_UNITS - 1]) {
        MAX_UTF16_UNITS - 1
    } else {
        MAX_UTF16_UNITS
    }
}
