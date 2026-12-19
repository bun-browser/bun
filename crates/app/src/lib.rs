//! Sandboxed entry point loaded by `bootstrap.exe` on Windows.

#[cfg(all(target_os = "windows", feature = "sandbox"))]
pub mod shared;

#[cfg(all(target_os = "windows", feature = "sandbox"))]
mod win;
