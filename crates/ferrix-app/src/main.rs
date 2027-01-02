//! The program for computers. Android and iOS start the library by
//! themselves, see `packaging/mobile`.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    ferrix_app::main()
}
