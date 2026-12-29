//! The program that the phone's browser runs. The page calls `phone::web::start` once it is loaded
//! (`crates/phone/page/start.ts`).

#[cfg(target_arch = "wasm32")]
fn main() {
    // Names the crate, so that what it gives to the page isn't left out.
    phone::web::ready();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    eprintln!("This runs in a browser only. crates/phone-server/README.md says how.");
    std::process::ExitCode::FAILURE
}
