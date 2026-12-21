// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

use std::{
    ffi::{CStr, CString},
    rc::Rc,
    sync::Arc,
};

use wpp::{
    AsciiStr,
    WppField,
    etw::{BorrowedDescriptor, DescriptorBlock, EVENT_DATA_DESCRIPTOR, event_data},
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

fn single_segment_bytes<F: WppField + ?Sized>(field: &F) -> (usize, Vec<u8>) {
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
    let [_, desc] = (unsafe { event_data(&event) }) else {
        panic!("expected a single payload descriptor");
    };
    let bytes =
        unsafe { std::slice::from_raw_parts(desc.Ptr as *const u8, desc.Size as usize).to_vec() };
    (desc.Ptr, bytes)
}

#[test]
fn custom_field_passes_through_without_copy() {
    let field = CustomField(42_u32.to_ne_bytes());
    let (ptr, bytes) = single_segment_bytes(&field);
    assert_eq!(bytes, 42_u32.to_ne_bytes());
    assert_eq!(ptr, field.0.as_ptr() as usize);
    assert_eq!(CustomField::TYPE_NAME, "ItemLong");
    assert_eq!(CustomField::FORMAT_SPEC, "!lu!");
}

#[test]
fn references_borrow_field_bytes_not_pointer_bytes() {
    let field = CustomField(42_u32.to_ne_bytes());
    let borrowed: &CustomField = &field;
    let nested: &&CustomField = &borrowed;

    let (ptr, bytes) = single_segment_bytes(&nested);
    assert_eq!(bytes, 42_u32.to_ne_bytes());
    assert_eq!(ptr, field.0.as_ptr() as usize);
    assert_eq!(
        <&CustomField as WppField>::TYPE_NAME,
        CustomField::TYPE_NAME
    );
    assert_eq!(
        <&&CustomField as WppField>::FORMAT_SPEC,
        CustomField::FORMAT_SPEC
    );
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
fn c_strings_keep_their_null_terminated_encoding() {
    assert_eq!(single_segment_bytes(c"hello").1, b"hello\0");

    let string = CString::new("hello").unwrap();
    assert_eq!(single_segment_bytes(&string).1, b"hello\0");
}

#[test]
fn counted_strings_borrow_the_buffer_and_prefix_its_byte_length() {
    fn check(field: impl WppField, buffer: *const u8, len: u16) {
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
        let [_, count, payload] = (unsafe { event_data(&event) }) else {
            panic!("expected a length and a payload");
        };
        assert_eq!(count.Size, 2);
        assert_eq!(unsafe { *(count.Ptr as *const [u8; 2]) }, len.to_le_bytes());
        assert_eq!(payload.Ptr, buffer as usize);
        assert_eq!(payload.Size, u32::from(len));
    }

    for text in ["", "a\0b", "é"] {
        check(AsciiStr(text), text.as_ptr(), text.len() as u16);
    }
    let mut owned = "x".repeat(u16::MAX as usize - 1);
    owned.push('x');
    check(AsciiStr(owned.as_str()), owned.as_ptr(), u16::MAX);
    owned.pop();
    owned.push('é');
    let buffer = owned.as_ptr();
    check(AsciiStr(owned), buffer, u16::MAX - 1);
}

#[test]
fn borrowed_primitive_preserves_encoding() {
    let value = 42_u32;
    assert_eq!(single_segment_bytes(&&value).1, value.to_ne_bytes());
}
