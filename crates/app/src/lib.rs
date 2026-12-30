// Rust 2021 | crates/app/src/lib.rs | BloxSketch app shell: Slint screens on top of pocketframe-session | desktop and Android (cdylib)
//! `controller` holds the state and translates input, `menu` has the pure helpers of the main menu,
//! `storage` opens the project folder, `pinch` adapts Slint's two-finger gesture, `orientation` asks
//! the host for portrait or landscape, `shell` binds all of it to the Slint window.
pub mod chrome;
pub mod controller;
pub mod menu;
pub mod orientation;
pub mod pinch;
pub mod shell;
pub mod storage;

#[cfg(all(target_os = "android", feature = "jni-orientation"))]
mod android;
