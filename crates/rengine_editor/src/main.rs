//! Print the editor build contract without opening a GPU device.

use rengine_runtime::{FIXED_HZ, PROTOCOL_VERSION, VIEWPORT_FORMAT};

fn main() {
    println!(
        "REngine editor {} | protocol {PROTOCOL_VERSION} | {FIXED_HZ} Hz | {VIEWPORT_FORMAT:?}",
        env!("CARGO_PKG_VERSION")
    );
    println!("Phase 0 build information only. The native window is planned for Phase 1.");
}
