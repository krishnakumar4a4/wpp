// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `trace!()` is called
// with invalid args

#![feature(codeview_annotation, core_os)]

use wpp::{Level, trace, wpp_control_guids};

wpp_control_guids!(
    Provider "71d70337-14c7-4016-8dba-3092ac3c4d9c" { General }
);

struct MyType(i32);

fn main() {
    use Provider::Keyword::General;

    let my_val = MyType(5);
    let str_val = String::from("Hello");

    // Single unsupported arg
    trace!(
        Level::Info,
        General,
        "Single unsupported arg: {}",
        Some(42u32)
    );

    // Multiple unsupported args
    // Suppressing rustfmt so that we can test diagnostics on a single line
    #[rustfmt::skip]
    trace!(Level::Info, General, " Multiple unsupported args: {}, {}, {}", Some(42u32), &str_val, my_val);

    // Unknown arg
    trace!(
        Level::Info,
        General,
        "Unknown arg: {}",
        unknown
    );
}
