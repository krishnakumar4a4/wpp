// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0


// Tests diagnostics when `WppField` is derived
// on invalid or unsupported types

use wpp::WppField;

// --- Non-enum types ---
#[derive(WppField)]
struct Struct(u8);

#[derive(WppField)]
union Union {
    value: u8,
}

// --- Unsupported enum shapes ---
#[derive(WppField)]
#[repr(u8)]
enum WithPayload {
    Data(u8),
}

#[derive(WppField)]
#[repr(u8)]
enum Generic<const N: usize> {
    Value,
}

#[derive(WppField)]
enum Empty {}

// --- Missing or unsupported reprs ---
// No repr
#[derive(WppField)]
enum Missing {
    Value,
}

// Non-supported repr
#[derive(WppField)]
#[repr(i32)]
enum Signed {
    Value,
}

// Expressions in enum variants
#[derive(WppField)]
#[repr(u8)]
enum Expression {
    Value = 1 << 2,
}

fn main() {}
