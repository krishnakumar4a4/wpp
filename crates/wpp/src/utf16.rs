// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

//! UTF-16LE counted string buffers for WPP `ItemPWString` serialization.
//!
//! `ItemPWString` frames a UTF-16LE payload with a little-endian `u16` **byte**
//! length (always even, at most `65_534` bytes / `32_767` `u16` code units).
//! Storing that 2-byte prefix inline at the start of the buffer allows both
//! ETW and IFR to emit the entire field as a single descriptor segment.

use alloc::vec::Vec;
use core::{
    mem::{self, MaybeUninit},
    ptr,
    slice,
};

/// Non-null zero-length slice used when an optional trailing segment is empty,
/// ensuring IFR's null-terminated `WppAutoLogTrace` varargs never see `NULL`.
static EMPTY_SEGMENT: [u8; 1] = [0];

/// Maximum number of UTF-16 code units representable by a WPP `ItemPWString`
/// (`32_767` code units = `65_534` bytes, the largest even `u16` byte length).
pub const MAX_UTF16_UNITS: usize = (u16::MAX as usize) / 2;

/// Default inline stack capacity (in UTF-16 code units) for
/// [`crate::StackStr`], [`crate::SpillStr`], and plain `str`/`String` fields.
pub const DEFAULT_STACK_UTF16_UNITS: usize = 64;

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
    /// UTF-16 code units without allocating on the heap.
    ///
    /// Never splits a UTF-16 surrogate pair.
    #[inline]
    pub fn from_str_truncating(s: &str) -> Self {
        const {
            assert!(
                N <= MAX_UTF16_UNITS,
                "PrefixedUtf16 capacity exceeds ItemPWString 32,767 code-unit limit"
            );
            assert!(mem::offset_of!(Self, units) == mem::size_of::<u16>());
        }
        let mut out = Self {
            byte_len_le: 0,
            units: [const { MaybeUninit::uninit() }; N],
        };
        let (written, _) = encode_utf16_prefix(s, &mut out.units);
        out.byte_len_le = ((written * 2) as u16).to_le();
        out
    }

    /// Returns the initialized wire bytes `[byte_len_le, utf16_le_payload...]`.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        let byte_len = usize::from(u16::from_le(self.byte_len_le));
        // SAFETY: `#[repr(C)]` lays out `byte_len_le` (align 2, size 2)
        // immediately before `units` (align 2) with zero inter-field padding.
        // Every constructor initializes `units[..byte_len / 2]` and guarantees
        // `byte_len <= 2 * N`.
        unsafe { slice::from_raw_parts(ptr::from_ref(self).cast::<u8>(), 2 + byte_len) }
    }

    /// Returns the number of initialized UTF-16 code units in this buffer.
    #[inline]
    pub fn unit_len(&self) -> usize {
        usize::from(u16::from_le(self.byte_len_le)) / 2
    }
}

/// Stack-first UTF-16LE counted string buffer that keeps up to `N` leading
/// code units inline on the stack and spills only the remaining overflow tail
/// to a fallibly allocated `Vec<u16>`.
///
/// The wire payload is emitted as two contiguous segments:
/// 1. `[total_byte_len_le: u16, inline_units...]` from the stack buffer.
/// 2. `[overflow_units...]` from the heap (empty when the string fits inline).
///
/// Because ETW and IFR concatenate descriptor segments sequentially, the first
/// `N` units never need to be copied onto the heap and only excess units are
/// allocated. If heap allocation fails (`try_reserve_exact`), this gracefully
/// falls back to emitting the already-encoded inline stack prefix rather than
/// panicking.
pub struct Utf16Buf<const N: usize> {
    inline: PrefixedUtf16<N>,
    overflow: Vec<u16>,
}

impl<const N: usize> Utf16Buf<N> {
    /// Encodes `s` into UTF-16LE, storing up to `N` leading code units inline
    /// on the stack and spilling only the remaining units (up to
    /// [`MAX_UTF16_UNITS`] total) to the heap.
    #[inline]
    pub fn encode_str(s: &str) -> Self {
        const {
            assert!(
                N <= MAX_UTF16_UNITS,
                "Utf16Buf capacity exceeds ItemPWString 32,767 code-unit limit"
            );
            assert!(mem::offset_of!(PrefixedUtf16<N>, units) == mem::size_of::<u16>());
        }

        let mut inline = PrefixedUtf16 {
            byte_len_le: 0,
            units: [const { MaybeUninit::uninit() }; N],
        };
        let (written, remaining) = encode_utf16_prefix(s, &mut inline.units);

        if remaining.is_empty()
            || remaining
                .chars()
                .next()
                .is_none_or(|ch| written + ch.len_utf16() > MAX_UTF16_UNITS)
        {
            inline.byte_len_le = ((written * 2) as u16).to_le();
            return Self {
                inline,
                overflow: Vec::new(),
            };
        }

        let max_more = MAX_UTF16_UNITS - written;
        if let Some(overflow) = encode_utf16_tail(remaining, max_more) {
            let total_units = written + overflow.len();
            inline.byte_len_le = ((total_units * 2) as u16).to_le();
            Self { inline, overflow }
        } else {
            inline.byte_len_le = ((written * 2) as u16).to_le();
            Self {
                inline,
                overflow: Vec::new(),
            }
        }
    }

    /// Returns `(inline_segment, overflow_segment)` whose concatenation forms
    /// the complete `[total_byte_len_le: u16, utf16_le_payload...]` wire bytes.
    #[inline]
    pub fn segments(&self) -> (&[u8], &[u8]) {
        let total_units = usize::from(u16::from_le(self.inline.byte_len_le)) / 2;
        let inline_units = total_units - self.overflow.len();
        // SAFETY: `PrefixedUtf16<N>` is `#[repr(C)]` with `byte_len_le` (2 B)
        // immediately followed by `units` with zero padding, and `encode_str`
        // initialized `units[..inline_units]` where `inline_units <= N`.
        let inline_bytes = unsafe {
            slice::from_raw_parts(
                ptr::from_ref(&self.inline).cast::<u8>(),
                2 + inline_units * 2,
            )
        };
        let overflow_bytes = if self.overflow.is_empty() {
            &EMPTY_SEGMENT[..0]
        } else {
            // SAFETY: `self.overflow` contains initialized LE `u16` code units.
            unsafe {
                slice::from_raw_parts(self.overflow.as_ptr().cast::<u8>(), self.overflow.len() * 2)
            }
        };
        (inline_bytes, overflow_bytes)
    }

    /// Returns `true` if any overflow units spilled onto the heap.
    #[inline]
    pub fn is_heap(&self) -> bool {
        !self.overflow.is_empty()
    }
}

/// Non-generic single-pass UTF-8 -> UTF-16LE prefix encoder.
///
/// Writes as many whole `char`s from `s` as fit into `dst` (in little-endian
/// `u16` representation) and returns `(units_written, remaining_str)`.
fn encode_utf16_prefix<'a>(s: &'a str, dst: &mut [MaybeUninit<u16>]) -> (usize, &'a str) {
    if dst.is_empty() || s.is_empty() {
        return (0, s);
    }

    // Bounded ASCII fast path: inspecting at most `dst.len()` bytes avoids
    // scanning the full tail of long strings on truncating paths. Every ASCII
    // byte is a complete 1-byte UTF-8 char, so byte index `n` is guaranteed to
    // be a UTF-8 char boundary.
    let bytes = s.as_bytes();
    let n = bytes.len().min(dst.len());
    if bytes[..n].is_ascii() {
        for i in 0..n {
            dst[i].write(u16::from(bytes[i]).to_le());
        }
        return (n, &s[n..]);
    }

    let mut written = 0;
    let mut tmp = [0u16; 2];
    for (byte_idx, ch) in s.char_indices() {
        let encoded = ch.encode_utf16(&mut tmp);
        if written + encoded.len() > dst.len() {
            return (written, &s[byte_idx..]);
        }
        dst[written].write(encoded[0].to_le());
        if encoded.len() == 2 {
            dst[written + 1].write(encoded[1].to_le());
        }
        written += encoded.len();
    }

    (written, "")
}

/// Non-generic cold spill helper that encodes only the overflow tail beyond the
/// inline stack buffer into a fallibly allocated `Vec<u16>`.
#[cold]
#[inline(never)]
fn encode_utf16_tail(remaining: &str, max_units: usize) -> Option<Vec<u16>> {
    // Fast path for pure-ASCII overflow tail: exact unit count is known in
    // O(1).
    let ascii_cap = remaining.len().min(max_units);
    if remaining.as_bytes()[..ascii_cap].is_ascii() {
        let mut vec = Vec::new();
        vec.try_reserve_exact(ascii_cap).ok()?;
        vec.extend(
            remaining.as_bytes()[..ascii_cap]
                .iter()
                .map(|&b| u16::from(b).to_le()),
        );
        return Some(vec);
    }

    // Every valid UTF-8 scalar produces at most as many UTF-16 code units as
    // its UTF-8 byte length (1->1, 2->1, 3->1, 4->2), so `remaining.len()` is a
    // tight upper bound that guarantees zero reallocations and no OOM panics.
    let upper_bound = remaining.len().min(max_units);
    let mut vec = Vec::new();
    vec.try_reserve_exact(upper_bound).ok()?;

    let mut tmp = [0u16; 2];
    for ch in remaining.chars() {
        let encoded = ch.encode_utf16(&mut tmp);
        if vec.len() + encoded.len() > max_units {
            break;
        }
        vec.push(encoded[0].to_le());
        if encoded.len() == 2 {
            vec.push(encoded[1].to_le());
        }
    }

    Some(vec)
}

/// Computes the clamped UTF-16 unit count for a native `&[u16]` slice,
/// avoiding splitting a surrogate pair at [`MAX_UTF16_UNITS`].
#[inline]
pub fn clamped_utf16_unit_len(units: &[u16]) -> usize {
    let mut len = units.len().min(MAX_UTF16_UNITS);
    if units.len() > MAX_UTF16_UNITS && len > 0 {
        // High surrogate range: 0xD800..=0xDBFF
        let last = units[len - 1];
        if (0xD800..=0xDBFF).contains(&last) {
            len -= 1;
        }
    }
    len
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use core::mem;

    use super::{MAX_UTF16_UNITS, PrefixedUtf16, Utf16Buf, clamped_utf16_unit_len};

    #[test]
    fn prefixed_utf16_char_layout_and_encoding() {
        assert_eq!(mem::size_of::<PrefixedUtf16<2>>(), 6);
        assert_eq!(mem::align_of::<PrefixedUtf16<2>>(), 2);

        assert_eq!(
            PrefixedUtf16::from_char('A').as_bytes(),
            &[0x02, 0x00, 0x41, 0x00]
        );
        assert_eq!(
            PrefixedUtf16::from_char('é').as_bytes(),
            &[0x02, 0x00, 0xE9, 0x00]
        );
        assert_eq!(
            PrefixedUtf16::from_char('中').as_bytes(),
            &[0x02, 0x00, 0x2D, 0x4E]
        );
        assert_eq!(
            PrefixedUtf16::from_char('\u{FFFF}').as_bytes(),
            &[0x02, 0x00, 0xFF, 0xFF]
        );
        assert_eq!(
            PrefixedUtf16::from_char('\0').as_bytes(),
            &[0x02, 0x00, 0x00, 0x00]
        );
        assert_eq!(
            PrefixedUtf16::from_char('😀').as_bytes(),
            &[0x04, 0x00, 0x3D, 0xD8, 0x00, 0xDE]
        );
        assert_eq!(
            PrefixedUtf16::from_char('\u{10FFFF}').as_bytes(),
            &[0x04, 0x00, 0xFF, 0xDB, 0xFF, 0xDF]
        );
    }

    #[test]
    fn stack_truncation_respects_surrogate_boundaries_and_zero_cap() {
        let empty = PrefixedUtf16::<4>::from_str_truncating("");
        assert_eq!(empty.as_bytes(), &[0x00, 0x00]);

        let zero_cap = PrefixedUtf16::<0>::from_str_truncating("hello");
        assert_eq!(zero_cap.as_bytes(), &[0x00, 0x00]);

        // "a😀" needs 1 + 2 = 3 units; with N = 2, emoji must NOT be split.
        let truncated = PrefixedUtf16::<2>::from_str_truncating("a😀b");
        assert_eq!(truncated.unit_len(), 1);
        assert_eq!(truncated.as_bytes(), &[0x02, 0x00, b'a', 0x00]);

        // With N = 3, "a😀" fits completely.
        let exact = PrefixedUtf16::<3>::from_str_truncating("a😀b");
        assert_eq!(exact.unit_len(), 3);
        assert_eq!(
            exact.as_bytes(),
            &[0x06, 0x00, b'a', 0x00, 0x3D, 0xD8, 0x00, 0xDE]
        );
    }

    fn concat_segments<const N: usize>(buf: &Utf16Buf<N>) -> alloc::vec::Vec<u8> {
        let (inline, overflow) = buf.segments();
        let mut out = alloc::vec::Vec::with_capacity(inline.len() + overflow.len());
        out.extend_from_slice(inline);
        out.extend_from_slice(overflow);
        out
    }

    #[test]
    fn utf16_buf_inline_and_spill_boundaries() {
        // Empty stays inline even for N = 0.
        let empty = Utf16Buf::<0>::encode_str("");
        assert!(!empty.is_heap());
        assert_eq!(empty.segments(), (&[0x00, 0x00][..], &[][..]));

        // Non-empty with N = 0 keeps 2-byte prefix inline and spills only
        // units.
        let spill_zero = Utf16Buf::<0>::encode_str("hi");
        assert!(spill_zero.is_heap());
        assert_eq!(
            spill_zero.segments(),
            (&[0x04, 0x00][..], &[b'h', 0x00, b'i', 0x00][..])
        );

        // Exact N stays inline (ASCII).
        let exact_ascii = Utf16Buf::<4>::encode_str("abcd");
        assert!(!exact_ascii.is_heap());
        assert_eq!(exact_ascii.segments().0.len(), 10);
        assert!(exact_ascii.segments().1.is_empty());

        // N + 1 keeps first N units inline and spills only 1 unit (2 B) to
        // heap.
        let spill_ascii = Utf16Buf::<4>::encode_str("abcde");
        assert!(spill_ascii.is_heap());
        assert_eq!(
            spill_ascii.segments(),
            (
                &[10, 0, b'a', 0, b'b', 0, b'c', 0, b'd', 0][..],
                &[b'e', 0][..]
            )
        );

        // Unicode string whose UTF-8 byte length > N but UTF-16 unit length <=
        // N stays inline. "éééé" = 8 UTF-8 bytes, 4 UTF-16 code units.
        let inline_unicode = Utf16Buf::<4>::encode_str("éééé");
        assert!(!inline_unicode.is_heap());
        assert_eq!(
            concat_segments(&inline_unicode),
            &[8, 0, 0xE9, 0, 0xE9, 0, 0xE9, 0, 0xE9, 0]
        );

        // Surrogate crossing N boundary keeps the 1 written unit inline
        // (never reading the uninitialized 2nd slot) and spills the emoji.
        let spill_surrogate = Utf16Buf::<2>::encode_str("a😀");
        assert!(spill_surrogate.is_heap());
        assert_eq!(
            spill_surrogate.segments(),
            (&[6, 0, b'a', 0][..], &[0x3D, 0xD8, 0x00, 0xDE][..])
        );
    }

    #[test]
    fn utf16_buf_caps_at_max_units_without_splitting_surrogate() {
        // 32_766 'a's + '😀' (2 units) = 32_768 units -> must cap at 32_766
        // units.
        let mut s = String::with_capacity(MAX_UTF16_UNITS + 4);
        for _ in 0..(MAX_UTF16_UNITS - 1) {
            s.push('a');
        }
        s.push('😀');

        let buf = Utf16Buf::<16>::encode_str(&s);
        assert!(buf.is_heap());
        let (inline, overflow) = buf.segments();
        assert_eq!(inline.len(), 2 + 16 * 2);
        assert_eq!(overflow.len(), (MAX_UTF16_UNITS - 1 - 16) * 2);
        let expected_byte_len = ((MAX_UTF16_UNITS - 1) * 2) as u16;
        assert_eq!(&inline[..2], &expected_byte_len.to_le_bytes());
        assert_eq!(
            inline.len() + overflow.len(),
            2 + usize::from(expected_byte_len)
        );
    }

    #[test]
    fn clamped_utf16_slice_avoids_dangling_high_surrogate() {
        let mut units = alloc::vec![b'a' as u16; MAX_UTF16_UNITS + 1];
        assert_eq!(clamped_utf16_unit_len(&units), MAX_UTF16_UNITS);

        // Place a high surrogate at the last included slot (index
        // MAX_UTF16_UNITS - 1).
        units[MAX_UTF16_UNITS - 1] = 0xD83D;
        units[MAX_UTF16_UNITS] = 0xDE00;
        assert_eq!(clamped_utf16_unit_len(&units), MAX_UTF16_UNITS - 1);
    }
}
