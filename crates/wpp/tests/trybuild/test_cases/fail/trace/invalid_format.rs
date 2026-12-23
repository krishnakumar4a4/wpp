// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `trace!()` is called
// with invalid format strings

#![feature(codeview_annotation, core_os)]

use wpp::{trace, wpp_control_guids};

wpp_control_guids!(
    Provider "23417c9b-b0e2-4b01-9168-3d610e2cde97" { General }
);

fn main() {
    // Missing format string
    trace!(wpp::Level::Info, Provider::Keyword::General, 42u32, 1.5);
    trace!(wpp::Level::Info, Provider::Keyword::General);

    // Missing comma after format string
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: {}, {}" 42u32);

    // Args don't match placeholders
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: {}");
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: {}, {}", 42u32);
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: {}, {}", 42u32, 1.5, "hey");
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data:", 42u32);

    // Unsupported format specifier (placeholders must always be empty)
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: {:x}", 42u32);
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: {:p}", 42u32);
    let val = 42u32;
    trace!(wpp::Level::Info, Provider::Keyword::General, "{val}", 42u32);
    trace!(wpp::Level::Info, Provider::Keyword::General, "{0}", 42u32);

    // Unmatched braces
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: { ms", 1.5);
    trace!(wpp::Level::Info, Provider::Keyword::General, "Data: } ms", 1.5);

    // Format string not a literal (only literals are supported)
    const MESSAGE: &str = "Not a literal";
    trace!(wpp::Level::Info, Provider::Keyword::General, MESSAGE);
}
