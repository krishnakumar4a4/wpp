// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

//! Trait implemented by types that can be serialized into ETW event data.

use alloc::{
    borrow::{Cow, ToOwned},
    boxed::Box,
    ffi::CString,
    rc::Rc,
    string::String,
    sync::Arc,
};
use core::ffi::CStr;

use crate::{
    GUID,
    etw::{BorrowedDescriptor, DescriptorBlock},
    utf16::{DEFAULT_STACK_UTF16_UNITS, PrefixedUtf16, Utf16Buf, clamped_utf16_unit_len},
};

/// A field that can be serialized into WPP ETW/IFR event data.
///
/// The associated constants are resolved during monomorphization, allowing
/// `codeview_annotation` to emit the concrete type name into the PDB.
///
/// [`Self::prepare`] is invoked lazily by `trace!` only when ETW or IFR
/// tracing is enabled, so disabled trace sites pay zero encoding or allocation
/// cost.
///
/// The payload and its framing must match [`Self::TYPE_NAME`] and
/// [`Self::FORMAT_SPEC`]. Any implementation reading raw memory must uphold
/// Rust's slice validity requirements, including never exposing uninitialized
/// padding.
pub trait WppField {
    /// The WPP reader type used to decode this field from the event payload.
    const TYPE_NAME: &'static str;

    /// The WPP printf-style specifier used to render this field.
    const FORMAT_SPEC: &'static str;

    /// Scratch state created only when tracing is enabled (for example, a
    /// length prefix or UTF-16LE buffer). Use `()` when payload bytes can be
    /// borrowed directly from `self`.
    type Prepared;

    /// Prepares any scratch data required to emit this field's wire bytes.
    fn prepare(&self) -> Self::Prepared;

    /// Returns the descriptor block borrowing payload bytes from `self` and/or
    /// `prepared`.
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a;
}

impl<T: WppField + ?Sized> WppField for &T {
    type Prepared = T::Prepared;

    const FORMAT_SPEC: &'static str = T::FORMAT_SPEC;
    const TYPE_NAME: &'static str = T::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        T::prepare(*self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        T::descriptors(*self, prepared)
    }
}

impl<T: WppField + ?Sized> WppField for &mut T {
    type Prepared = T::Prepared;

    const FORMAT_SPEC: &'static str = T::FORMAT_SPEC;
    const TYPE_NAME: &'static str = T::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        T::prepare(*self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        T::descriptors(*self, prepared)
    }
}

impl<T: WppField + ?Sized> WppField for Box<T> {
    type Prepared = T::Prepared;

    const FORMAT_SPEC: &'static str = T::FORMAT_SPEC;
    const TYPE_NAME: &'static str = T::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        T::prepare(self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        T::descriptors(self, prepared)
    }
}

impl<T: WppField + ?Sized> WppField for Rc<T> {
    type Prepared = T::Prepared;

    const FORMAT_SPEC: &'static str = T::FORMAT_SPEC;
    const TYPE_NAME: &'static str = T::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        T::prepare(self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        T::descriptors(self, prepared)
    }
}

impl<T: WppField + ?Sized> WppField for Arc<T> {
    type Prepared = T::Prepared;

    const FORMAT_SPEC: &'static str = T::FORMAT_SPEC;
    const TYPE_NAME: &'static str = T::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        T::prepare(self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        T::descriptors(self, prepared)
    }
}

impl<T: ToOwned + WppField + ?Sized> WppField for Cow<'_, T> {
    type Prepared = T::Prepared;

    const FORMAT_SPEC: &'static str = T::FORMAT_SPEC;
    const TYPE_NAME: &'static str = T::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        T::prepare(self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        T::descriptors(self, prepared)
    }
}

macro_rules! impl_wpp_field {
    ($($ty:ty => ($name:literal, $format_spec:literal)),* $(,)?) => {
        $(
            impl WppField for $ty {
                const TYPE_NAME: &'static str = $name;
                const FORMAT_SPEC: &'static str = $format_spec;
                type Prepared = ();

                #[inline]
                fn prepare(&self) {}

                #[inline]
                fn descriptors<'a>(&'a self, _: &'a ()) -> impl DescriptorBlock + 'a {
                    let bytes = unsafe {
                        core::slice::from_raw_parts(
                            core::ptr::from_ref(self).cast::<u8>(),
                            core::mem::size_of::<Self>(),
                        )
                    };
                    [BorrowedDescriptor::new(bytes)]
                }
            }
        )*
    };
}

// This macro implements the WppField trait for primitive types with their
// corresponding type names and format specifiers derived from defaultwpp.ini.
// There are a few differences from the actual defaultwpp.ini definitions:
//  1. The u8 type uses the !u! format specifier instead of !c! to display it as
//     an unsigned decimal value rather than a character.
//  2. The i8 type uses the !u! format specifier to display it as an unsigned
//     decimal value because there is no equivalent signed 8-bit format
//     specifier that works with all decoders. The !hhd! format specifier works
//     only with UCRT-based decoders, including modern versions of tracefmt,
//     TDH, TraceView, !wmitrace, and !wdfkd, but not with legacy msvcrt-linked
//     decoders such as rcdrkd.
impl_wpp_field! {
    i8    => ("ItemChar", "!u!"),
    u8    => ("ItemUChar", "!u!"),
    i16   => ("ItemShort", "!hd!"),
    u16   => ("ItemShort", "!hu!"),
    i32   => ("ItemLong", "!ld!"),
    u32   => ("ItemLong", "!lu!"),
    i64   => ("ItemLongLong", "!I64d!"),
    u64   => ("ItemULongLong", "!I64u!"),
    f64   => ("ItemDouble", "!s!"),
    bool  => ("ItemListByte(false,true)", "!s!"),
    usize => ("ItemULongLong", "!I64u!"), // TODO: on 32 bit machines, this will be 4 bytes, handle it accordingly
    isize => ("ItemLongLong", "!I64d!"),
}

impl WppField for f32 {
    type Prepared = [u8; 8];

    const FORMAT_SPEC: &'static str = <f64 as WppField>::FORMAT_SPEC;
    const TYPE_NAME: &'static str = <f64 as WppField>::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        f64::from(*self).to_ne_bytes()
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(prepared)]
    }
}

impl WppField for char {
    type Prepared = PrefixedUtf16<2>;

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPWString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        PrefixedUtf16::from_char(*self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(prepared.as_bytes())]
    }
}

impl WppField for CStr {
    type Prepared = ();

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemString";

    #[inline]
    fn prepare(&self) {}

    #[inline]
    fn descriptors<'a>(&'a self, _: &'a ()) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(CStr::to_bytes_with_nul(self))]
    }
}

impl WppField for CString {
    type Prepared = ();

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemString";

    #[inline]
    fn prepare(&self) {}

    #[inline]
    fn descriptors<'a>(&'a self, _: &'a ()) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(CString::as_bytes_with_nul(self))]
    }
}

#[cfg(not(feature = "kernel_mode"))]
impl WppField for str {
    type Prepared = Utf16Buf<DEFAULT_STACK_UTF16_UNITS>;

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPWString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        Utf16Buf::encode_str(self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        let (inline, overflow) = prepared.segments();
        [
            BorrowedDescriptor::new(inline),
            BorrowedDescriptor::new(overflow),
        ]
    }
}

#[cfg(feature = "kernel_mode")]
impl WppField for str {
    type Prepared = PrefixedUtf16<DEFAULT_STACK_UTF16_UNITS>;

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPWString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        PrefixedUtf16::from_str_truncating(self)
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(prepared.as_bytes())]
    }
}

impl WppField for String {
    type Prepared = <str as WppField>::Prepared;

    const FORMAT_SPEC: &'static str = <str as WppField>::FORMAT_SPEC;
    const TYPE_NAME: &'static str = <str as WppField>::TYPE_NAME;

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        self.as_str().prepare()
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        self.as_str().descriptors(prepared)
    }
}

/// Zero-copy, zero-allocation single-byte counted string wrapper serialized as
/// WPP `ItemPString` (`!s!`).
///
/// Ideal for ASCII strings (or raw UTF-8 when decoding with `tracefmt -cp
/// utf8`). Emits two descriptors (`[u16_le_len, raw_bytes]`) with no heap
/// allocation or payload copy, truncating inputs over `65_535` bytes at the
/// last UTF-8 character boundary that fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsciiStr<S>(pub S);

/// Wraps a string for zero-copy `ItemPString` serialization.
#[inline]
pub const fn ascii<S>(value: S) -> AsciiStr<S> {
    AsciiStr(value)
}

impl<S: AsRef<str>> WppField for AsciiStr<S> {
    type Prepared = [u8; 2];

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        let s = self.0.as_ref();
        let mut len = s.len();
        if len > u16::MAX as usize {
            len = u16::MAX as usize;
            while !s.is_char_boundary(len) {
                len -= 1;
            }
        }
        (len as u16).to_le_bytes()
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        let len = usize::from(u16::from_le_bytes(*prepared));
        [
            BorrowedDescriptor::new(prepared),
            BorrowedDescriptor::new(&self.0.as_ref().as_bytes()[..len]),
        ]
    }
}

/// Zero-copy, zero-allocation native UTF-16 string wrapper serialized as WPP
/// `ItemPWString` (`!s!`).
///
/// Accepts any `AsRef<[u16]>` (such as `&[u16]`, `Vec<u16>`, `Box<[u16]>`, or a
/// slice borrowed from a Windows `UNICODE_STRING`), emitting two descriptors
/// (`[u16_le_byte_len, utf16_le_bytes]`). Inputs exceeding `32_767` code units
/// (`65_534` bytes) are truncated without splitting a surrogate pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Utf16Str<S>(pub S);

/// Wraps a native UTF-16 code-unit slice for zero-copy `ItemPWString`
/// serialization.
#[inline]
pub const fn utf16<S>(value: S) -> Utf16Str<S> {
    Utf16Str(value)
}

#[cfg(target_endian = "little")]
impl<S: AsRef<[u16]>> WppField for Utf16Str<S> {
    type Prepared = [u8; 2];

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPWString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        let units = clamped_utf16_unit_len(self.0.as_ref());
        ((units * 2) as u16).to_le_bytes()
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        let byte_len = usize::from(u16::from_le_bytes(*prepared));
        let slice = self.0.as_ref();
        // SAFETY: On little-endian targets, `&[u16]` bytes are already
        // valid UTF-16LE with no padding, and `byte_len <= slice.len() * 2`.
        let bytes = unsafe { core::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), byte_len) };
        [
            BorrowedDescriptor::new(prepared),
            BorrowedDescriptor::new(bytes),
        ]
    }
}

/// Fixed-capacity stack-only UTF-8 -> UTF-16LE string wrapper serialized as a
/// single-descriptor WPP `ItemPWString` (`!s!`).
///
/// Never allocates on the heap (safe at any kernel IRQL, including
/// `>= DISPATCH_LEVEL`). Encodes up to `N` UTF-16 code units on the stack and
/// truncates the remainder without splitting a surrogate pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackStr<S, const N: usize = DEFAULT_STACK_UTF16_UNITS>(pub S);

impl<S> StackStr<S> {
    /// Wraps `value` using the default inline stack budget
    /// ([`DEFAULT_STACK_UTF16_UNITS`]).
    #[inline]
    pub const fn new(value: S) -> Self {
        Self(value)
    }
}

impl<S: AsRef<str>, const N: usize> WppField for StackStr<S, N> {
    type Prepared = PrefixedUtf16<N>;

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPWString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        PrefixedUtf16::from_str_truncating(self.0.as_ref())
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(prepared.as_bytes())]
    }
}

/// Stack-first UTF-8 -> UTF-16LE string wrapper with fallible heap spill,
/// serialized as a two-descriptor WPP `ItemPWString` (`!s!`).
///
/// Up to `N` leading UTF-16 code units are stored inline on the stack (zero
/// heap allocation when the string fits). Longer strings spill only the
/// remaining overflow units (up to `32_767` units total) to a `Vec<u16>` via
/// `try_reserve_exact`; if allocation fails, the already-encoded inline stack
/// prefix is emitted instead of panicking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpillStr<S, const N: usize = DEFAULT_STACK_UTF16_UNITS>(pub S);

impl<S> SpillStr<S> {
    /// Wraps `value` using the default inline stack budget
    /// ([`DEFAULT_STACK_UTF16_UNITS`]).
    #[inline]
    pub const fn new(value: S) -> Self {
        Self(value)
    }
}

impl<S: AsRef<str>, const N: usize> WppField for SpillStr<S, N> {
    type Prepared = Utf16Buf<N>;

    const FORMAT_SPEC: &'static str = "!s!";
    const TYPE_NAME: &'static str = "ItemPWString";

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        Utf16Buf::encode_str(self.0.as_ref())
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        let (inline, overflow) = prepared.segments();
        [
            BorrowedDescriptor::new(inline),
            BorrowedDescriptor::new(overflow),
        ]
    }
}

/// Fixed-capacity string assembled during const evaluation for a PDB
/// annotation.
#[doc(hidden)]
pub struct AnnotationString<const CAPACITY: usize> {
    bytes: [u8; CAPACITY],
    len: usize,
}

impl<const CAPACITY: usize> AnnotationString<CAPACITY> {
    #[doc(hidden)]
    pub const fn concat(prefix: &str, value: &str, suffix: &str) -> Self {
        let mut bytes = [0; CAPACITY];
        let mut len = 0;
        let parts = [prefix.as_bytes(), value.as_bytes(), suffix.as_bytes()];
        let mut part_index = 0;

        while part_index < parts.len() {
            let part = parts[part_index];
            let mut byte_index = 0;
            while byte_index < part.len() {
                assert!(
                    len < CAPACITY,
                    "WPP annotation string exceeds its buffer capacity"
                );
                bytes[len] = part[byte_index];
                len += 1;
                byte_index += 1;
            }
            part_index += 1;
        }

        Self { bytes, len }
    }

    #[doc(hidden)]
    pub const fn concat_parts(parts: &[&str]) -> Self {
        let mut bytes = [0; CAPACITY];
        let mut len = 0;
        let mut part_index = 0;

        while part_index < parts.len() {
            let part = parts[part_index].as_bytes();
            let mut byte_index = 0;
            while byte_index < part.len() {
                assert!(
                    len < CAPACITY,
                    "WPP annotation string exceeds its buffer capacity"
                );
                bytes[len] = part[byte_index];
                len += 1;
                byte_index += 1;
            }
            part_index += 1;
        }

        Self { bytes, len }
    }

    #[doc(hidden)]
    pub const fn event_format_line(typev_name: &str, event_id: u16, format_parts: &[&str]) -> Self {
        let mut result = Self {
            bytes: [0; CAPACITY],
            len: 0,
        };

        result.push_str("#typev ");
        result.push_str(typev_name);
        result.push_byte(b' ');
        result.push_u16(event_id);
        result.push_str(" \"");

        let mut index = 0;
        while index < format_parts.len() {
            result.push_str(format_parts[index]);
            index += 1;
        }

        result
    }

    #[doc(hidden)]
    pub const fn tmf_header_line(
        decode_guid: &GUID,
        provider_name: &str,
        source_file: &str,
    ) -> Self {
        let mut result = Self {
            bytes: [0; CAPACITY],
            len: 0,
        };

        result.push_guid(decode_guid);
        result.push_byte(b' ');
        result.push_str(provider_name);
        result.push_str(" // SRC=");
        result.push_str(source_file);
        result.push_str(" MJ= MN=");

        result
    }

    const fn push_guid(&mut self, guid: &GUID) {
        self.push_hex_bytes(&guid.data1.to_be_bytes());
        self.push_byte(b'-');
        self.push_hex_bytes(&guid.data2.to_be_bytes());
        self.push_byte(b'-');
        self.push_hex_bytes(&guid.data3.to_be_bytes());
        self.push_byte(b'-');
        self.push_hex_byte(guid.data4[0]);
        self.push_hex_byte(guid.data4[1]);
        self.push_byte(b'-');
        self.push_hex_byte(guid.data4[2]);
        self.push_hex_byte(guid.data4[3]);
        self.push_hex_byte(guid.data4[4]);
        self.push_hex_byte(guid.data4[5]);
        self.push_hex_byte(guid.data4[6]);
        self.push_hex_byte(guid.data4[7]);
    }

    const fn push_hex_bytes(&mut self, bytes: &[u8]) {
        let mut index = 0;
        while index < bytes.len() {
            self.push_hex_byte(bytes[index]);
            index += 1;
        }
    }

    const fn push_hex_byte(&mut self, byte: u8) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        self.push_byte(HEX[(byte >> 4) as usize]);
        self.push_byte(HEX[(byte & 0x0F) as usize]);
    }

    const fn push_str(&mut self, value: &str) {
        let bytes = value.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            self.push_byte(bytes[index]);
            index += 1;
        }
    }

    const fn push_byte(&mut self, value: u8) {
        assert!(
            self.len < CAPACITY,
            "WPP annotation string exceeds its buffer capacity"
        );
        self.bytes[self.len] = value;
        self.len += 1;
    }

    const fn push_u16(&mut self, value: u16) {
        let divisor = if value >= 10_000 {
            10_000
        } else if value >= 1_000 {
            1_000
        } else if value >= 100 {
            100
        } else if value >= 10 {
            10
        } else {
            1
        };
        let mut remaining = value;
        let mut current_divisor = divisor;

        loop {
            self.push_byte(b'0' + (remaining / current_divisor) as u8);
            remaining %= current_divisor;
            if current_divisor == 1 {
                break;
            }
            current_divisor /= 10;
        }
    }

    #[doc(hidden)]
    pub const fn as_str(&self) -> &str {
        let bytes = unsafe { core::slice::from_raw_parts(self.bytes.as_ptr(), self.len) };
        unsafe { core::str::from_utf8_unchecked(bytes) }
    }
}

/// Computes a decode GUID for a given module and provider combination
#[doc(hidden)]
pub const fn compute_decode_guid(module_path: &str, provider_guid: &GUID) -> GUID {
    // The GUID consists of two 64-bit hashes joined together

    // Create hash 1 from the inputs
    let mut hash = fnv1a_64(&provider_guid.data1.to_le_bytes());
    hash = fnv1a_64_update(hash, &provider_guid.data2.to_le_bytes());
    hash = fnv1a_64_update(hash, &provider_guid.data3.to_le_bytes());
    hash = fnv1a_64_update(hash, &provider_guid.data4);
    hash = fnv1a_64_update(hash, module_path.as_bytes());

    // Set first half to hash 1
    let data1 = (hash & 0xFFFF_FFFF) as u32;
    let data2 = ((hash >> 32) & 0xFFFF) as u16;
    let data3 = (((hash >> 48) & 0x0FFF) as u16) | 0x4000; // Top nibble = 0x4 indicates UUID v4

    // Create hash 2 from hash 1
    let hash2 = fnv1a_64(&hash.to_le_bytes());

    // Set second half to hash 2
    let mut data4 = hash2.to_le_bytes();
    data4[0] = (data4[0] & 0x3F) | 0x80; // Top two bits of data4[0] = 0b10 indicates RFC 4122 variant

    GUID {
        data1,
        data2,
        data3,
        data4,
    }
}

/// Computes a stable event ID from a format string and its monomorphized WPP
/// field types and format specifiers.
#[doc(hidden)]
pub const fn compute_event_id(format: &str, type_names: &[&str], format_specs: &[&str]) -> u16 {
    assert!(type_names.len() == format_specs.len());

    let mut hash = fnv1a_64(format.as_bytes());
    let mut index = 0;

    while index < type_names.len() {
        hash = fnv1a_64_update(hash, &[0]);
        hash = fnv1a_64_update(hash, type_names[index].as_bytes());
        hash = fnv1a_64_update(hash, &[0]);
        hash = fnv1a_64_update(hash, format_specs[index].as_bytes());

        index += 1;
    }

    ((hash % 65_534) + 1) as u16
}

const fn fnv1a_64(bytes: &[u8]) -> u64 {
    const FNV1A_OFFSET_BASIS: u64 = 0xCBF29CE484222325;
    fnv1a_64_update(FNV1A_OFFSET_BASIS, bytes)
}

const fn fnv1a_64_update(mut hash: u64, bytes: &[u8]) -> u64 {
    const FNV1A_PRIME: u64 = 0x100000001B3;

    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(FNV1A_PRIME);
        index += 1;
    }

    hash
}

#[cfg(test)]
mod tests {
    use super::{AnnotationString, GUID, WppField, compute_decode_guid, compute_event_id};

    #[test]
    fn bool_uses_wpp_item_list_format() {
        assert_eq!(<bool as WppField>::TYPE_NAME, "ItemListByte(false,true)");
        assert_eq!(<bool as WppField>::FORMAT_SPEC, "!s!");
    }

    #[test]
    fn floats_use_wpp_double_format() {
        assert_eq!(<f64 as WppField>::TYPE_NAME, "ItemDouble");
        assert_eq!(<f64 as WppField>::FORMAT_SPEC, "!s!");
        assert_eq!(<f32 as WppField>::TYPE_NAME, "ItemDouble");
        assert_eq!(<f32 as WppField>::FORMAT_SPEC, "!s!");
        assert_eq!(3.25_f32.prepare(), 3.25_f64.to_ne_bytes());
        assert_eq!(WppField::prepare(&&3.25_f32), 3.25_f64.to_ne_bytes());
    }

    #[test]
    fn chars_use_counted_utf16_wpp_format() {
        assert_eq!(<char as WppField>::TYPE_NAME, "ItemPWString");
        assert_eq!(<char as WppField>::FORMAT_SPEC, "!s!");

        let ascii = 'A'.prepare();
        assert_eq!(ascii.as_bytes(), &[0x02, 0x00, 0x41, 0x00]);
        assert_eq!(WppField::prepare(&&'A').as_bytes(), ascii.as_bytes());

        assert_eq!('中'.prepare().as_bytes(), &[0x02, 0x00, 0x2D, 0x4E]);
        assert_eq!('\u{FFFF}'.prepare().as_bytes(), &[0x02, 0x00, 0xFF, 0xFF]);
        assert_eq!('\0'.prepare().as_bytes(), &[0x02, 0x00, 0x00, 0x00]);

        let emoji = '😀'.prepare();
        assert_eq!(emoji.as_bytes(), &[0x04, 0x00, 0x3D, 0xD8, 0x00, 0xDE]);
        assert_eq!(WppField::prepare(&&'😀').as_bytes(), emoji.as_bytes());
        assert_eq!(
            '\u{10FFFF}'.prepare().as_bytes(),
            &[0x04, 0x00, 0xFF, 0xDB, 0xFF, 0xDF]
        );
    }

    #[test]
    fn event_id_includes_field_types() {
        let format = "Generic values: first={}, second={}";
        let integer = compute_event_id(format, &["ItemLong", "ItemString"], &["!ld!", "!s!"]);
        let irql = compute_event_id(
            format,
            &["ItemListByte(Low,APC,DPC)", "ItemString"],
            &["!s!", "!s!"],
        );

        assert_ne!(integer, irql);
    }

    #[test]
    fn event_id_includes_format_specs() {
        let format = "value={}";
        let signed = compute_event_id(format, &["ItemLong"], &["!ld!"]);
        let unsigned = compute_event_id(format, &["ItemLong"], &["!lu!"]);

        assert_ne!(signed, unsigned);
    }

    #[test]
    fn event_format_line_contains_schema_id() {
        const LINE: AnnotationString<128> = AnnotationString::event_format_line(
            "main_rs42",
            12345,
            &["%0value=%10", "!ld!", "\" //   LEVEL=INFO"],
        );

        assert_eq!(
            LINE.as_str(),
            "#typev main_rs42 12345 \"%0value=%10!ld!\" //   LEVEL=INFO"
        );
    }

    const PROVIDER_GUID1: GUID = GUID {
        data1: 0xCB94_DEFB,
        data2: 0x592A,
        data3: 0x4509,
        data4: [0x8F, 0x2E, 0x54, 0xF2, 0x04, 0x92, 0x96, 0x69],
    };

    const PROVIDER_GUID2: GUID = GUID {
        data1: 0xA1B2_C3D4,
        data2: 0xE5F6,
        data3: 0x7890,
        data4: [0xAB, 0xCD, 0xEF, 0x12, 0x34, 0x56, 0x78, 0x90],
    };

    #[test]
    fn decode_guid_returns_same_guid_for_same_module_and_provider() {
        let a = compute_decode_guid("my_crate::device", &PROVIDER_GUID1);
        let b = compute_decode_guid("my_crate::device", &PROVIDER_GUID1);

        assert_eq!(a, b);
    }

    #[test]
    fn decode_guid_returns_different_guids_for_different_module_but_same_provider() {
        let a = compute_decode_guid("my_crate::device", &PROVIDER_GUID1);
        let b = compute_decode_guid("my_crate::queue", &PROVIDER_GUID1);

        assert_ne!(a, b);
    }

    #[test]
    fn decode_guid_returns_different_guids_for_same_module_but_different_provider() {
        let a = compute_decode_guid("my_crate::device", &PROVIDER_GUID1);
        let b = compute_decode_guid("my_crate::device", &PROVIDER_GUID2);

        assert_ne!(a, b);
    }

    #[test]
    fn decode_guid_returns_different_guids_for_different_module_and_provider() {
        let a = compute_decode_guid("my_crate::device", &PROVIDER_GUID1);
        let b = compute_decode_guid("my_crate::queue", &PROVIDER_GUID2);

        assert_ne!(a, b);
    }

    #[test]
    fn decode_guid_has_v4_and_rfc4122_variant_bits() {
        let guid = compute_decode_guid("my_crate::device", &PROVIDER_GUID1);

        assert_eq!(guid.data3 & 0xF000, 0x4000);
        assert_eq!(guid.data4[0] & 0xC0, 0x80);
    }

    #[test]
    fn tmf_header_line_formats_guid_provider_and_source_file() {
        const GUID_WITH_LEADING_ZEROS: GUID = GUID {
            data1: 0x04A0_00EF,
            data2: 0x001B,
            data3: 0x40CD,
            data4: [0x80, 0x09, 0x01, 0x23, 0x45, 0x67, 0x89, 0xAB],
        };

        const LINE: AnnotationString<128> =
            AnnotationString::tmf_header_line(&GUID_WITH_LEADING_ZEROS, "MyProvider", "device.rs");

        assert_eq!(
            LINE.as_str(),
            "04a000ef-001b-40cd-8009-0123456789ab MyProvider // SRC=device.rs MJ= MN="
        );
    }
}
