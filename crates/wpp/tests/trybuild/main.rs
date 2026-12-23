// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

#[rustversion::nightly]
#[test]
fn macro_diagnostics() {
    let tests = trybuild::TestCases::new();

    // Skip pass tests in kernel mode because
    // trybuild runs them as a user mode app which
    // cannot link to kernel mode ETW APIs
    #[cfg(not(feature = "kernel_mode"))]
    tests.pass("tests/trybuild/test_cases/pass/*.rs");

    tests.compile_fail("tests/trybuild/test_cases/fail/*/*.rs");
}
