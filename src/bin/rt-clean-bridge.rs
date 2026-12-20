//! rt-clean-bridge: Rust bridge endpoint for stitch slice 6.
//!
//! Serves NtUserEnumDisplayMonitors (0x104a) on a unix datagram
//! socket in the NKVC wire shape Wine win32u redirect speaks
//! (RUSTYTREE_WIN32K_CROSSING_SOCK), answer routed through the
//! Norns WeaverTable:
//!   route=clean (default): local PAL answer only
//!     (RUSTYTREE_DISPLAY_MONITORS geometry, else DRM outputs,
//!     else no reply = caller fails closed, never invented).
//!   route=dual + dirty frame file arg: guest answer vs clean,
//!     divergence = no reply.
//!   route=dirty + dirty frame file arg: guest answer only.
//!
//! Usage: rt-clean-bridge <sock-path> [dirty-frame.bin]
//! Env:   RUSTYTREE_WIN32K_ROUTE=clean|dual|dirty
use std::os::unix::net::UnixDatagram;

use orakernel::nk_adapter::ChannelFrame;
use orakernel::pal::{host_display_monitors, OpRoute, WeaverTable};
use orakernel::win32k_crossing::{handle_bridge_request, Win32kResponse};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: rt-clean-bridge <sock-path> [dirty-frame.bin]");
        std::process::exit(2);
    }
    let sock_path = &args[1];
    let dirty = args.get(2).map(|path| {
        let bytes = std::fs::read(path).expect("read dirty frame file");
        let frame = ChannelFrame::decode(&bytes).expect("dirty frame NKVC decode");
        Win32kResponse::decode_frame(&frame).expect("dirty frame response decode")
    });
    let mut weaver = WeaverTable::default();
    let route = std::env::var("RUSTYTREE_WIN32K_ROUTE").unwrap_or_else(|_| "clean".into());
    weaver.set_route(
        0x104a,
        match route.as_str() {
            "dirty" => OpRoute::Dirty,
            "dual" => OpRoute::DualRun,
            _ => OpRoute::Clean,
        },
    );
    let _ = std::fs::remove_file(sock_path);
    let sock = UnixDatagram::bind(sock_path).expect("bind bridge socket");
    eprintln!("rt-clean-bridge: route={route} sock={sock_path}");
    let mut buf = [0u8; 4096];
    let mut served = 0u64;
    loop {
        let (n, addr) = match sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("rt-clean-bridge: recv error {e}");
                continue;
            }
        };
        match handle_bridge_request(&buf[..n], &mut weaver, dirty.as_ref(), host_display_monitors()) {
            Some(reply) => {
                if let Some(path) = addr.as_pathname() {
                    let _ = sock.send_to(&reply, path);
                    served += 1;
                    eprintln!(
                        "rt-clean-bridge: served={served} clean={} dual={} dirty={} divergences={}",
                        weaver.clean_served(),
                        weaver.dual_served(),
                        weaver.dirty_served(),
                        weaver.divergences()
                    );
                }
            }
            None => eprintln!("rt-clean-bridge: no reply (fail closed) len={n}"),
        }
    }
}
