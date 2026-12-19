//! Print the headless build contract without binding a network socket.

use rengine_collab::PROTOCOL_VERSION;

fn main() {
    println!(
        "REngine server {} | protocol {PROTOCOL_VERSION}",
        env!("CARGO_PKG_VERSION")
    );
    println!("Phase 0 build information only. Room hosting is planned for Phase 3.");
}
