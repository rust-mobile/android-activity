//! Cargo entry point for the Android runner. Use one integration test
//! binary so all scenarios share the device and build lock.
#[path = "../cases/mod.rs"]
mod cases;
mod runner;
