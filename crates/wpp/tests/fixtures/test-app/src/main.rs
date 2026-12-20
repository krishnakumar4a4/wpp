// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

//! Dedicated user-mode fixture application for WPP end-to-end tracing tests.

#![feature(codeview_annotation)]
#![feature(core_os)]

use std::{
    borrow::Cow,
    ffi::{CStr, CString},
    rc::Rc,
    sync::Arc,
};

use ProviderA::Keyword::*;
use ProviderB::Keyword::*;
use wpp::{
    AsciiStr,
    Level::*,
    SpillStr,
    StackStr,
    Utf16Str,
    WppField,
    etw::{BorrowedDescriptor, DescriptorBlock},
    trace,
    wpp_control_guids,
};

const SOME_CONST_VALUE: usize = 1024 * 40;

struct CustomHexField([u8; 4]);

impl CustomHexField {
    fn new(value: u32) -> Self {
        Self(value.to_ne_bytes())
    }
}

impl WppField for CustomHexField {
    type Prepared = ();

    const FORMAT_SPEC: &'static str = "!#x!";
    const TYPE_NAME: &'static str = "ItemLong";

    fn prepare(&self) {}

    fn descriptors<'a>(&'a self, _: &'a ()) -> impl DescriptorBlock + 'a {
        [BorrowedDescriptor::new(&self.0)]
    }
}

#[allow(dead_code)]
#[repr(u8)]
#[derive(Clone, Copy, wpp::WppField)]
enum SampleByteState {
    Unknown = 0,
    Starting = 1,
    Ready = 2,
}

#[allow(dead_code)]
#[repr(u16)]
#[derive(Clone, Copy, wpp::WppField)]
enum SampleShortState {
    Unknown = 0,
    Warning = 10,
    Failed = 100,
}

#[allow(dead_code)]
#[repr(u32)]
#[derive(Clone, Copy, wpp::WppField)]
enum SampleLongState {
    Offline = 0,
    Online = 1,
    Recovering = 2,
}

#[allow(dead_code)]
#[repr(u8)]
#[derive(Clone, Copy, wpp::WppField)]
enum SampleImplicitState {
    Unknown,
    Starting,
    Ready,
}

#[allow(dead_code)]
#[repr(u16)]
#[derive(Clone, Copy, wpp::WppField)]
enum SampleMixedState {
    Unknown,
    Warning = 10,
    Failed,
}

// Dedicated test-only control GUIDs so E2E tests do not collide with examples.
wpp_control_guids!(
    ProviderA "7f4c9a12-8b3d-4e56-9a01-2c3d4e5f6071" {
        General,
        Literals,
        Variables,
        Enums,
        Work,
        Submod,
    }
    ProviderB "9a8b7c6d-5e4f-4123-89ab-cdef01234567" {
        Generics,
        Extra,
    }
);

mod submod;

fn main() {
    // SAFETY: Tracing is cleaned up before the application exits.
    unsafe { wpp_tracing::init() };

    // Basic PID, zero-argument message, and severity levels.
    trace!(Info, General, "E2E app started, pid={}", std::process::id());
    trace!(Info, General, "Plain message with no arguments");
    trace!(Critical, General, "Critical alert code={}", 999_u32);
    trace!(Error, General, "Error occurred status={}", -1_i32);
    trace!(Warning, General, "Warning threshold={}", 80_u16);

    // Booleans and string representations (including empty string).
    // Use `CString::from` rather than `CString::new(...).expect(...)` to avoid
    // an upstream LLVM/rustc CodeView bug where MIR-inlining `Result::expect`
    // emits `ChangeFile` in `S_INLINESITE` with `DEBUG_S_INLINEELINES` sig=0,
    // causing `dbghelp.dll` / `tracepdb.exe` to skip annotations in `main`.
    let owned_cstr = CString::from(c"c-owned");
    let owned_str = String::from("owned-str");
    trace!(
        Info,
        Literals,
        "Flags and strings: ok={}, fail={}, cstr={}, cstring={}, str={}, owned={}, empty=[{}], \
         embedded={}, tail={}",
        true,
        false,
        c"c-lit",
        owned_cstr,
        "str-slice",
        owned_str,
        "",
        String::from("before\0after").as_str(),
        42_u32
    );

    // Unicode scalar values (`char` and `&char`), including ASCII, BMP,
    // supplementary-plane surrogate pairs, comma literal, and NUL followed by
    // another field.
    let emoji = '😀';
    trace!(
        Info,
        Literals,
        "Chars: ascii={}, accented={}, cjk={}, emoji={}, comma={}, nul=[{}], after={}",
        'A',
        'é',
        '中',
        &emoji,
        ',',
        '\0',
        42_u32
    );

    // Explicit string scenarios: ASCII (`ItemPString`), native UTF-16
    // (`ItemPWString`), stack-only truncating UTF-8, stack+spill UTF-8,
    // `Cow<str>`, and smart-pointer strings (`Box<str>`, `Rc<String>`,
    // `Arc<str>`).
    let fixtures = make_string_fixtures();
    trace!(
        Info,
        Literals,
        "String scenarios: ascii={}, utf16={}, trunc={}, wide={}, cow={}, box={}, rc={}, arc={}",
        AsciiStr("ascii-zero-alloc"),
        Utf16Str(fixtures.native_utf16.as_slice()),
        StackStr::<_, 4>("truncate-me"),
        SpillStr::<_, 4>("spill-to-heap-😀"),
        &fixtures.cow_str,
        &fixtures.boxed_str,
        &fixtures.rc_string,
        &fixtures.arc_str
    );

    // Signed and unsigned literals, including byte values rendered as decimals.
    trace!(
        Info,
        Literals,
        "Signed literals: i8={}, i16={}, i32={}, i64={}, isize={}",
        b'A' as i8,
        -1600_i16,
        -320_000_i32,
        -64_000_000_000_i64,
        -42_isize
    );
    trace!(
        Info,
        Literals,
        "Unsigned literals: u8={}, u16={}, u32={}, u64={}, usize={}",
        130_u8,
        60_000_u16,
        4_000_000_000_u32,
        18_000_000_000_000_000_000_u64,
        SOME_CONST_VALUE
    );

    // Variables, borrowed reference, and manual WppField implementation.
    let v1: i8 = b'B' as i8;
    let v2: i16 = -1600;
    let v3: i32 = -320_000;
    let v4: i64 = -64_000_000_000;
    let v5: isize = -42;
    let u1: u8 = 255;
    let u2: u16 = 60_000;
    let u3: u32 = 4_000_000_000;
    let u4: u64 = 18_000_000_000_000_000_000;
    let u5: usize = SOME_CONST_VALUE;
    let custom_field = CustomHexField::new(0xDEAD_BEEF);

    trace!(
        Info,
        Variables,
        "Signed variables and ref: v1={}, v2={}, v3={}, v4={}, v5={}, ref_v3={}",
        v1,
        v2,
        v3,
        v4,
        v5,
        &v3
    );
    trace!(
        Info,
        Variables,
        "Unsigned variables and custom: u1={}, u2={}, u3={}, u4={}, u5={}, custom={}",
        u1,
        u2,
        u3,
        u4,
        u5,
        custom_field
    );

    // Trace CStr, owned String, and borrowed &str alongside smart-pointer
    // fields.
    let boxed = Box::new(42_u32);
    let boxed_text = Box::<CStr>::from(c"boxed");
    trace!(
        Info,
        Variables, "Box fields: value={}, text={}", &boxed, &boxed_text
    );

    let shared = Rc::new(-42_i32);
    let shared_text = String::from("rc-shared");
    trace!(
        Info,
        Variables, "Rc fields: value={}, text={}", &shared, shared_text
    );

    let atomic_shared = Arc::new(SampleByteState::Ready);
    let atomic_shared_text: &str = "arc-shared";
    trace!(
        Info,
        Variables, "Arc fields: state={}, text={}", &atomic_shared, atomic_shared_text
    );

    // Custom derived enum fields.
    let e1 = SampleByteState::Ready;
    trace!(
        Info,
        Enums,
        "Custom enums: byte={}, short={}, long={}, implicit={}, mixed={}",
        e1,
        SampleShortState::Warning,
        SampleLongState::Recovering,
        SampleImplicitState::Ready,
        SampleMixedState::Failed
    );

    // Repeated Verbose emissions from the same call site.
    let mut total = 0_u64;
    for item in 1..=5_u32 {
        total += u64::from(item);
        trace!(
            Verbose,
            Work, "Processed item={}, running total={}", item, total
        );
    }

    // Submodule trace (distinct per-module decode GUID).
    submod::emit_submodule_trace();

    // Generic monomorphizations on the second provider, including distinct
    // Rust types sharing the same WPP wire type (i32/u32 -> ItemLong,
    // i16/u16 -> ItemShort).
    trace_generic_values(123_i32, "generic-str");
    trace_generic_values(i32::MAX, i16::MAX);
    trace_generic_values(u32::MAX, u16::MAX);

    trace!(Info, Extra, "Secondary extra message: tag={}", "done");

    // SAFETY: All tracing above is synchronous and has completed.
    unsafe { wpp_tracing::cleanup() };
}

struct StringFixtures {
    native_utf16: Vec<u16>,
    cow_str: Cow<'static, str>,
    boxed_str: Box<str>,
    rc_string: Rc<String>,
    arc_str: Arc<str>,
}

#[inline(never)]
fn make_string_fixtures() -> StringFixtures {
    StringFixtures {
        native_utf16: "utf16-é😀".encode_utf16().collect(),
        cow_str: Cow::Borrowed("cow-str"),
        boxed_str: Box::from("box-str"),
        rc_string: Rc::new(String::from("rc-str")),
        arc_str: Arc::from("arc-str"),
    }
}

fn trace_generic_values<T: wpp::WppField, U: wpp::WppField>(first: T, second: U) {
    trace!(
        Info,
        Generics, "Generic values: first={}, second={}", first, second
    );
}
