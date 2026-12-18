// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

use std::{
    borrow::Cow,
    ffi::{CStr, CString},
    rc::Rc,
    sync::Arc,
};

use wpp::{
    AsciiStr,
    MAX_UTF16_UNITS,
    SpillStr,
    StackStr,
    Utf16Str,
    WppField,
    ascii,
    etw::{BorrowedDescriptor, DescriptorBlock, EVENT_DATA_DESCRIPTOR, event_data},
    utf16,
};

struct CustomField([u8; 4]);

impl WppField for CustomField {
    type Prepared = ();

    const FORMAT_SPEC: &'static str = "!lu!";
    const TYPE_NAME: &'static str = "ItemLong";

    fn prepare(&self) {}

    fn descriptors<'a>(&'a self, _: &'a ()) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(&self.0)]
    }
}

#[derive(wpp::WppField)]
#[repr(u8)]
enum ByteState {
    Unknown,
    Starting,
    Ready,
}

#[derive(wpp::WppField)]
#[repr(u16)]
enum ShortState {
    Unknown,
    Warning = 10,
    Failed,
}

#[derive(wpp::WppField)]
#[repr(u32)]
enum LongState {
    Offline,
    Online,
    Recovering = 100_000,
}

fn collect_segments<F: WppField + ?Sized>(field: &F) -> Vec<(usize, Vec<u8>)> {
    #[repr(C)]
    struct Event<B: DescriptorBlock>(EVENT_DATA_DESCRIPTOR, B);

    let prepared = field.prepare();
    let event = Event(
        EVENT_DATA_DESCRIPTOR {
            Ptr: 0,
            Size: 0,
            Reserved: 0,
        },
        field.descriptors(&prepared),
    );
    let descs = unsafe { event_data(&event) };
    descs[1..]
        .iter()
        .map(|d| {
            let bytes = if d.Size == 0 {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(d.Ptr as *const u8, d.Size as usize).to_vec() }
            };
            (d.Ptr, bytes)
        })
        .collect()
}

fn single_segment_bytes<F: WppField + ?Sized>(field: &F) -> (usize, Vec<u8>) {
    let mut segs = collect_segments(field);
    assert_eq!(segs.len(), 1, "expected exactly 1 descriptor segment");
    segs.pop().unwrap()
}

fn wire_bytes<F: WppField + ?Sized>(field: &F) -> Vec<u8> {
    collect_segments(field)
        .into_iter()
        .flat_map(|(_, bytes)| bytes)
        .collect()
}

fn encode_expected_pwstring(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut out = Vec::with_capacity(2 + units.len() * 2);
    out.extend_from_slice(&((units.len() * 2) as u16).to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[test]
fn custom_field_borrows_directly_without_copy() {
    let field = CustomField(42_u32.to_ne_bytes());
    let (ptr, bytes) = single_segment_bytes(&field);
    assert_eq!(bytes, 42_u32.to_ne_bytes());
    assert_eq!(ptr, field.0.as_ptr() as usize);
    assert_eq!(CustomField::TYPE_NAME, "ItemLong");
    assert_eq!(CustomField::FORMAT_SPEC, "!lu!");
}

#[test]
fn references_and_mut_references_borrow_field_bytes_not_pointer_bytes() {
    let mut field = CustomField(42_u32.to_ne_bytes());
    let expected_ptr = field.0.as_ptr() as usize;

    let borrowed: &CustomField = &field;
    let nested: &&CustomField = &borrowed;
    let (ptr, bytes) = single_segment_bytes(&nested);
    assert_eq!(bytes, 42_u32.to_ne_bytes());
    assert_eq!(ptr, expected_ptr);
    assert_eq!(
        <&CustomField as WppField>::TYPE_NAME,
        CustomField::TYPE_NAME
    );
    assert_eq!(
        <&&CustomField as WppField>::FORMAT_SPEC,
        CustomField::FORMAT_SPEC
    );

    let mut_ref: &mut CustomField = &mut field;
    let (mut_ptr, mut_bytes) = single_segment_bytes(&mut_ref);
    assert_eq!(mut_bytes, 42_u32.to_ne_bytes());
    assert_eq!(mut_ptr, expected_ptr);
}

fn assert_smart_pointer_encoding<Pointer, Pointee>(field: Pointer, expected: &[u8])
where
    Pointer: WppField + AsRef<Pointee>,
    Pointee: WppField + ?Sized,
{
    let (pointee_ptr, _) = single_segment_bytes(field.as_ref());
    let (ptr, bytes) = single_segment_bytes(&field);

    assert_eq!(bytes, expected);
    assert_eq!(ptr, pointee_ptr);
    assert_eq!(Pointer::TYPE_NAME, Pointee::TYPE_NAME);
    assert_eq!(Pointer::FORMAT_SPEC, Pointee::FORMAT_SPEC);
}

#[test]
fn smart_pointers_forward_non_copy_fields_without_copying() {
    let bytes = 42_u32.to_ne_bytes();
    assert_smart_pointer_encoding(Box::new(CustomField(bytes)), &bytes);
    assert_smart_pointer_encoding(Rc::new(CustomField(bytes)), &bytes);
    assert_smart_pointer_encoding(Arc::new(CustomField(bytes)), &bytes);
}

#[test]
fn smart_pointers_forward_unsized_c_string_fields() {
    let string = c"smart pointer";
    let bytes = string.to_bytes_with_nul();
    assert_smart_pointer_encoding(Box::<CStr>::from(string), bytes);
    assert_smart_pointer_encoding(Rc::<CStr>::from(string), bytes);
    assert_smart_pointer_encoding(Arc::<CStr>::from(string), bytes);
}

#[test]
fn nested_smart_pointers_forward_pointee_encoding() {
    let bytes = 42_u32.to_ne_bytes();
    let field = Box::new(Rc::new(Arc::new(CustomField(bytes))));
    assert_smart_pointer_encoding(field, &bytes);
}

#[test]
fn derived_byte_enum_does_not_require_copy() {
    for (state, expected) in [
        (ByteState::Unknown, 0),
        (ByteState::Starting, 1),
        (ByteState::Ready, 2),
    ] {
        assert_eq!(single_segment_bytes(&state).1, &[expected]);
    }
    assert_eq!(ByteState::TYPE_NAME, "ItemListByte(Unknown,Starting,Ready)");
    assert_eq!(ByteState::FORMAT_SPEC, "!s!");
}

#[test]
fn derived_short_enum_preserves_sparse_and_implicit_discriminants() {
    for (state, expected) in [
        (ShortState::Unknown, 0_u16),
        (ShortState::Warning, 10),
        (ShortState::Failed, 11),
    ] {
        assert_eq!(single_segment_bytes(&state).1, expected.to_ne_bytes());
    }
    assert_eq!(
        ShortState::TYPE_NAME,
        "ItemListShort(Unknown,Warning=10,Failed)"
    );
    assert_eq!(ShortState::FORMAT_SPEC, "!s!");
}

#[test]
fn derived_long_enum_preserves_discriminants() {
    for (state, expected) in [
        (LongState::Offline, 0_u32),
        (LongState::Online, 1),
        (LongState::Recovering, 100_000),
    ] {
        assert_eq!(single_segment_bytes(&state).1, expected.to_ne_bytes());
    }
    assert_eq!(
        LongState::TYPE_NAME,
        "ItemListLong(Offline,Online,Recovering=100000)"
    );
    assert_eq!(LongState::FORMAT_SPEC, "!s!");
}

#[test]
fn c_strings_and_cow_cstr_keep_null_terminated_encoding() {
    assert_eq!(single_segment_bytes(c"hello").1, b"hello\0");

    let string = CString::from(c"hello");
    assert_eq!(single_segment_bytes(&string).1, b"hello\0");
    assert_eq!(
        single_segment_bytes(&Box::new(string.clone())).1,
        b"hello\0"
    );

    let cow_borrowed: Cow<'_, CStr> = Cow::Borrowed(c"cow-cstr");
    let cow_owned: Cow<'_, CStr> = Cow::Owned(CString::from(c"cow-owned"));
    assert_eq!(single_segment_bytes(&cow_borrowed).1, b"cow-cstr\0");
    assert_eq!(single_segment_bytes(&cow_owned).1, b"cow-owned\0");
}

#[test]
fn chars_encode_as_counted_utf16le_including_refs_and_smart_pointers() {
    assert_eq!(<char as WppField>::TYPE_NAME, "ItemPWString");
    assert_eq!(<char as WppField>::FORMAT_SPEC, "!s!");

    let accented = 'é';
    let expected_accented = [0x02, 0x00, 0xE9, 0x00];
    assert_eq!(single_segment_bytes(&accented).1, expected_accented);
    assert_eq!(single_segment_bytes(&&accented).1, expected_accented);

    let mut ch = '😀';
    let expected_emoji = [0x04, 0x00, 0x3D, 0xD8, 0x00, 0xDE];
    assert_eq!(single_segment_bytes(&ch).1, expected_emoji);
    assert_eq!(single_segment_bytes(&&mut ch).1, expected_emoji);
    assert_eq!(single_segment_bytes(&Box::new(ch)).1, expected_emoji);
    assert_eq!(single_segment_bytes(&Rc::new(ch)).1, expected_emoji);
    assert_eq!(single_segment_bytes(&Arc::new(ch)).1, expected_emoji);
    assert_eq!(
        single_segment_bytes(&Box::new(Rc::new(Arc::new(ch)))).1,
        expected_emoji
    );
}

#[test]
fn ascii_strings_borrow_zero_copy_and_prefix_byte_length() {
    assert_eq!(<AsciiStr<&str> as WppField>::TYPE_NAME, "ItemPString");
    assert_eq!(<AsciiStr<&str> as WppField>::FORMAT_SPEC, "!s!");

    fn check<S: AsRef<str>>(field: AsciiStr<S>, buffer: *const u8, len: u16) {
        let segs = collect_segments(&field);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].1, len.to_le_bytes());
        assert_eq!(segs[1].0, buffer as usize);
        assert_eq!(segs[1].1.len(), usize::from(len));
    }

    for text in ["", "hello", "a\0b", "é"] {
        check(ascii(text), text.as_ptr(), text.len() as u16);
    }

    let mut owned = "x".repeat(u16::MAX as usize - 1);
    owned.push('x');
    check(ascii(owned.as_str()), owned.as_ptr(), u16::MAX);
    owned.pop();
    owned.push('é');
    let buffer = owned.as_ptr();
    check(ascii(owned), buffer, u16::MAX - 1);
}

#[test]
fn native_utf16_strings_borrow_zero_copy_and_respect_surrogate_limit() {
    assert_eq!(<Utf16Str<&[u16]> as WppField>::TYPE_NAME, "ItemPWString");
    assert_eq!(<Utf16Str<&[u16]> as WppField>::FORMAT_SPEC, "!s!");

    let sample: Vec<u16> = "Hi 😀".encode_utf16().collect();
    let segs = collect_segments(&utf16(sample.as_slice()));
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].1, ((sample.len() * 2) as u16).to_le_bytes());
    assert_eq!(segs[1].0, sample.as_ptr() as usize);
    assert_eq!(segs[1].1.len(), sample.len() * 2);

    // Owned containers (`Vec<u16>`, `Box<[u16]>`) work via `AsRef<[u16]>`.
    let boxed: Box<[u16]> = sample.clone().into_boxed_slice();
    assert_eq!(collect_segments(&utf16(boxed))[1].1, segs[1].1);

    // Empty slice produces 0-byte length prefix.
    let empty_segs = collect_segments(&utf16(&[][..]));
    assert_eq!(empty_segs[0].1, [0x00, 0x00]);
    assert!(empty_segs[1].1.is_empty());

    // Clamping at MAX_UTF16_UNITS backs off when a high surrogate sits at the
    // boundary.
    let mut huge = vec![b'a' as u16; MAX_UTF16_UNITS + 1];
    huge[MAX_UTF16_UNITS - 1] = 0xD83D;
    huge[MAX_UTF16_UNITS] = 0xDE00;
    let clamped_segs = collect_segments(&utf16(huge.as_slice()));
    let expected_bytes = ((MAX_UTF16_UNITS - 1) * 2) as u16;
    assert_eq!(clamped_segs[0].1, expected_bytes.to_le_bytes());
    assert_eq!(clamped_segs[1].1.len(), usize::from(expected_bytes));
}

#[test]
fn stack_strings_encode_utf16le_on_stack_and_truncate_cleanly() {
    assert_eq!(<StackStr<&str, 8> as WppField>::TYPE_NAME, "ItemPWString");
    assert_eq!(<StackStr<&str, 8> as WppField>::FORMAT_SPEC, "!s!");

    assert_eq!(
        single_segment_bytes(&StackStr::<_, 8>("hello")).1,
        encode_expected_pwstring("hello")
    );
    assert_eq!(
        single_segment_bytes(&StackStr::<_, 8>("é中😀")).1,
        encode_expected_pwstring("é中😀")
    );
    // Surrogate boundary: "a😀" is 3 units; budget of 2 truncates to "a".
    assert_eq!(
        single_segment_bytes(&StackStr::<_, 2>("a😀")).1,
        encode_expected_pwstring("a")
    );
    // Owned `String` inside default-sized `StackStr`.
    assert_eq!(
        single_segment_bytes(&StackStr::new(String::from("stack-owned"))).1,
        encode_expected_pwstring("stack-owned")
    );
}

#[test]
fn spill_strings_stay_inline_when_small_and_spill_only_tail_when_large() {
    assert_eq!(<SpillStr<&str, 4> as WppField>::TYPE_NAME, "ItemPWString");
    assert_eq!(<SpillStr<&str, 4> as WppField>::FORMAT_SPEC, "!s!");

    let small = SpillStr::<_, 4>("abcd");
    let small_prep = small.prepare();
    assert!(!small_prep.is_heap());
    let small_segs = collect_segments(&small);
    assert_eq!(small_segs.len(), 2);
    assert!(small_segs[1].1.is_empty());
    assert_eq!(wire_bytes(&small), encode_expected_pwstring("abcd"));

    let spilled_ascii = SpillStr::<_, 4>("abcdefgh");
    let spilled_ascii_prep = spilled_ascii.prepare();
    assert!(spilled_ascii_prep.is_heap());
    let spilled_segs = collect_segments(&spilled_ascii);
    // First 4 units + 2-byte total length prefix stay inline (10 B);
    // only the remaining 4 units (8 B) spill to the heap.
    assert_eq!(spilled_segs[0].1.len(), 10);
    assert_eq!(spilled_segs[1].1.len(), 8);
    assert_eq!(
        wire_bytes(&spilled_ascii),
        encode_expected_pwstring("abcdefgh")
    );

    let spilled_unicode = SpillStr::<_, 4>("héllo 😀 world");
    let spilled_unicode_prep = spilled_unicode.prepare();
    assert!(spilled_unicode_prep.is_heap());
    assert_eq!(
        wire_bytes(&spilled_unicode),
        encode_expected_pwstring("héllo 😀 world")
    );

    // Owned `String` inside `SpillStr` (both custom N and default N = 64).
    let owned = SpillStr::<_, 4>(String::from("owned-spill"));
    assert_eq!(wire_bytes(&owned), encode_expected_pwstring("owned-spill"));
    let owned_default = SpillStr::new(String::from("default-spill"));
    assert_eq!(
        wire_bytes(&owned_default),
        encode_expected_pwstring("default-spill")
    );
}

#[test]
fn plain_strings_compose_with_refs_cow_and_all_smart_pointers() {
    let expected = encode_expected_pwstring("hello 😀");
    let slice: &str = "hello 😀";
    let mut owned = String::from(slice);

    assert_eq!(<str as WppField>::TYPE_NAME, "ItemPWString");
    assert_eq!(<String as WppField>::TYPE_NAME, "ItemPWString");

    assert_eq!(wire_bytes(slice), expected);
    assert_eq!(wire_bytes(&slice), expected);
    assert_eq!(wire_bytes(&&slice), expected);
    assert_eq!(wire_bytes(&owned), expected);
    assert_eq!(wire_bytes(&&owned), expected);
    assert_eq!(wire_bytes(&&mut owned), expected);
    assert_eq!(wire_bytes(&owned.as_mut_str()), expected);

    assert_eq!(wire_bytes(&Box::<str>::from(slice)), expected);
    assert_eq!(wire_bytes(&Rc::<str>::from(slice)), expected);
    assert_eq!(wire_bytes(&Arc::<str>::from(slice)), expected);
    assert_eq!(wire_bytes(&Box::new(owned.clone())), expected);
    assert_eq!(wire_bytes(&Rc::new(owned.clone())), expected);
    assert_eq!(wire_bytes(&Arc::new(owned.clone())), expected);
    assert_eq!(wire_bytes(&Box::new(slice)), expected);
    assert_eq!(
        wire_bytes(&Box::new(Rc::new(Arc::<str>::from(slice)))),
        expected
    );

    let cow_borrowed: Cow<'_, str> = Cow::Borrowed(slice);
    let cow_owned: Cow<'_, str> = Cow::Owned(owned.clone());
    assert_eq!(wire_bytes(&cow_borrowed), expected);
    assert_eq!(wire_bytes(&cow_owned), expected);
    assert_eq!(wire_bytes(&Box::new(cow_owned)), expected);

    // Long string (> DEFAULT_STACK_UTF16_UNITS = 64): spills in user mode,
    // truncates at 64 UTF-16 units in kernel mode.
    let long = "a".repeat(100);
    let bytes = wire_bytes(long.as_str());
    #[cfg(not(feature = "kernel_mode"))]
    assert_eq!(bytes, encode_expected_pwstring(&long));
    #[cfg(feature = "kernel_mode")]
    assert_eq!(bytes, encode_expected_pwstring(&"a".repeat(64)));
}

#[test]
fn primitives_and_f32_work_with_refs_and_smart_pointers() {
    let value = 42_u32;
    assert_eq!(single_segment_bytes(&value).1, value.to_ne_bytes());
    assert_eq!(single_segment_bytes(&&value).1, value.to_ne_bytes());

    let f = 3.25_f32;
    assert_eq!(single_segment_bytes(&f).1, 3.25_f64.to_ne_bytes());
    assert_eq!(single_segment_bytes(&Box::new(f)).1, 3.25_f64.to_ne_bytes());
}
