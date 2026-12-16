//! NativeActivity and GameActivity input tests with a software-rendered event monitor.
#[cfg(target_os = "android")]
mod activity;
#[cfg(target_os = "android")]
#[path = "../cases/mod.rs"]
mod cases;
#[cfg(target_os = "android")]
mod checks;
#[cfg(any(target_os = "android", test))]
mod ui;
