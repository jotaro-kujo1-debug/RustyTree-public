//! Real Wayland protocol arm (feature `wayland`): binds
//! `zwlr_data_control_manager_v1` (wlr-data-control
//! unstable v1; ext-data-control-v1 staging carries the
//! same verbs) and drives the portable core in `lib.rs`.
//!
//! Relevance, plain: UE-V + NK arms + Wine Mono + fences,
//! one root/session/shell/profile — this is the host Linux
//! clipboard meeting the guest Windows clipboard through
//! the one svc85 state, not a second profile.
//!
//! Opt-in and fail-closed: `connect` is an honest error
//! when there is no compositor, no `wl_seat`, or no
//! data-control manager global. `established` stays false
//! even after a successful bind: only a real compositor
//! round-trip on a real host session proves the bridge,
//! and container tests cannot prove that. Payload bytes
//! are never logged; errors carry no payload content.

use crate::{Error, HostSend, HostWaylandBridge, Result, MIME_PLAIN, MIME_URI_LIST, MIME_UTF8};
use seat_clipboard::{Format, SeatClipboard, MAX_RENDER_BYTES};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

struct ArmState {
    bridge: HostWaylandBridge,
    clip: SeatClipboard,
    session: u32,
    user: String,
    sequence: u64,
    /// Offer proxy -> MIME types announced so far.
    offers: HashMap<wayland_client::backend::ObjectId, (ZwlrDataControlOfferV1, Vec<String>)>,
    /// Current selection offer, if any.
    selection: Option<ZwlrDataControlOfferV1>,
    selection_mimes: Vec<String>,
    /// Our source currently set as selection, if any.
    source: Option<ZwlrDataControlSourceV1>,
    /// Last refusal, for the caller to inspect. No payload.
    last_error: Option<String>,
}

impl ArmState {
    fn note_err(&mut self, e: Error) {
        self.last_error = Some(e.to_string());
    }
}

impl
    Dispatch<
        wayland_client::protocol::wl_registry::WlRegistry,
        wayland_client::globals::GlobalListContents,
    > for ArmState
{
    fn event(
        _state: &mut Self,
        _proxy: &wayland_client::protocol::wl_registry::WlRegistry,
        _event: wayland_client::protocol::wl_registry::Event,
        _data: &wayland_client::globals::GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(ArmState: ignore WlSeat);
delegate_noop!(ArmState: ignore ZwlrDataControlManagerV1);

impl Dispatch<ZwlrDataControlDeviceV1, ()> for ArmState {
    fn event(
        state: &mut Self,
        _device: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.insert(id.id(), (id, Vec::new()));
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                state.sequence += 1;
                let seq = state.sequence;
                match id {
                    Some(offer) => {
                        let mimes = state
                            .offers
                            .get(&offer.id())
                            .map(|(_, m)| m.clone())
                            .unwrap_or_default();
                        let refs: Vec<&str> = mimes.iter().map(|s| s.as_str()).collect();
                        match state.bridge.host_selection_changed(
                            &mut state.clip,
                            state.session,
                            &state.user.clone(),
                            seq,
                            &refs,
                        ) {
                            Ok(_) => {
                                state.selection = Some(offer);
                                state.selection_mimes = mimes;
                            }
                            Err(e) => {
                                // Refused whole (e.g. offer carries
                                // MIME types outside the allow-list):
                                // keep no selection, change nothing.
                                offer.destroy();
                                state.selection = None;
                                state.selection_mimes.clear();
                                state.note_err(e);
                            }
                        }
                    }
                    None => {
                        match state.bridge.host_selection_cleared(
                            &mut state.clip,
                            state.session,
                            &state.user.clone(),
                            seq,
                        ) {
                            Ok(_) => {
                                state.selection = None;
                                state.selection_mimes.clear();
                            }
                            Err(e) => state.note_err(e),
                        }
                    }
                }
            }
            zwlr_data_control_device_v1::Event::Finished => {
                state.note_err(Error::Arm("data-control device finished by compositor"));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for ArmState {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            if let Some((_, mimes)) = state.offers.get_mut(&offer.id()) {
                mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for ArmState {
    fn event(
        state: &mut Self,
        _source: &ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                let user = state.user.clone();
                match state.bridge.answer_host_send(
                    &mut state.clip,
                    state.session,
                    &user,
                    &mime_type,
                ) {
                    Ok(HostSend::Bytes(bytes)) => {
                        let mut file = std::fs::File::from(fd);
                        if file.write_all(&bytes).is_err() {
                            state.note_err(Error::Arm("writing host send fd failed"));
                        }
                    }
                    Ok(HostSend::VirtualStreamNeeded { .. }) => {
                        // Virtual files not staged yet: close
                        // the fd with no bytes, never fake a
                        // uri-list. Caller streams per index
                        // into staging, then re-offers.
                        drop(fd);
                        state.note_err(Error::Arm(
                            "host send before virtual files staged; stream per index, re-offer after staging",
                        ));
                    }
                    Ok(HostSend::RenderRequested { .. }) => {
                        // Guest has not supplied yet: close the fd
                        // with no bytes (honest empty paste, never
                        // fake data) and record why. Caller
                        // re-offers after the guest supplies.
                        drop(fd);
                        state.note_err(Error::Arm(
                            "host send before guest supply; render ticket issued, re-offer after supply",
                        ));
                    }
                    Err(e) => {
                        drop(fd);
                        state.note_err(e);
                    }
                }
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                state.source = None;
            }
            _ => {}
        }
    }
}

/// Connected host arm: compositor connection + data-control
/// device + the shared svc85 state. Constructing it proves
/// only that globals exist; `established` stays false.
pub struct WaylandHost {
    conn: Connection,
    queue: EventQueue<ArmState>,
    state: ArmState,
    manager: ZwlrDataControlManagerV1,
    device: ZwlrDataControlDeviceV1,
}

impl WaylandHost {
    /// Connect to the compositor named by the environment
    /// and bind seat + data-control manager. Arms the svc85
    /// state for `session`+`user` (session 0 refused by the
    /// membrane). Every failure is an honest error.
    pub fn connect(session: u32, user: &str) -> Result<Self> {
        let mut clip = SeatClipboard::new();
        clip.arm(session, user)?;
        let conn = Connection::connect_to_env()
            .map_err(|_| Error::Arm("no Wayland compositor reachable from environment"))?;
        let (globals, mut queue) = wayland_client::globals::registry_queue_init::<ArmState>(&conn)
            .map_err(|_| Error::Arm("Wayland registry init failed"))?;
        let qh = queue.handle();
        let seat: WlSeat = globals
            .bind(&qh, 1..=7, ())
            .map_err(|_| Error::Arm("compositor exposes no wl_seat"))?;
        let manager: ZwlrDataControlManagerV1 = globals
            .bind(&qh, 1..=2, ())
            .map_err(|_| Error::Arm("compositor exposes no zwlr_data_control_manager_v1"))?;
        let device = manager.get_data_device(&seat, &qh, ());
        let mut state = ArmState {
            bridge: HostWaylandBridge::new(),
            clip,
            session,
            user: user.to_string(),
            sequence: 0,
            offers: HashMap::new(),
            selection: None,
            selection_mimes: Vec::new(),
            source: None,
            last_error: None,
        };
        // Round-trip so the initial selection event (if any)
        // is processed before the caller relies on state.
        queue
            .roundtrip(&mut state)
            .map_err(|_| Error::Arm("Wayland round-trip failed"))?;
        Ok(Self {
            conn,
            queue,
            state,
            manager,
            device,
        })
    }

    /// Always false: bind success is not a proven clipboard
    /// round-trip on a real host session.
    pub fn established(&self) -> bool {
        false
    }

    pub fn clip(&self) -> &SeatClipboard {
        &self.state.clip
    }

    pub fn clip_mut(&mut self) -> &mut SeatClipboard {
        &mut self.state.clip
    }

    pub fn bridge(&self) -> &HostWaylandBridge {
        &self.state.bridge
    }

    pub fn last_error(&self) -> Option<&str> {
        self.state.last_error.as_deref()
    }

    /// Process pending compositor events once (blocking
    /// dispatch). Selection events drive the core.
    pub fn pump(&mut self) -> Result<()> {
        self.queue
            .blocking_dispatch(&mut self.state)
            .map_err(|_| Error::Arm("Wayland dispatch failed"))?;
        Ok(())
    }

    /// Offer the current guest advertisement to the host:
    /// create a data source, offer its MIME types (text +
    /// text/uri-list for CF_HDROP),
    /// set it as the selection. Send events are answered
    /// from the shared svc85 state in `pump`.
    pub fn offer_guest_selection(&mut self) -> Result<()> {
        let mimes = self.state.bridge.guest_offer_mimes(&self.state.clip);
        if mimes.is_empty() {
            return Err(Error::MimeNotOffered);
        }
        let qh = self.queue.handle();
        let source = self.manager.create_data_source(&qh, ());
        for m in &mimes {
            source.offer(m.to_string());
        }
        self.device.set_selection(Some(&source));
        self.state.source = Some(source);
        self.state.bridge.note_guest_advertise();
        self.conn
            .flush()
            .map_err(|_| Error::Arm("Wayland flush failed"))?;
        Ok(())
    }

    /// Fetch host selection bytes for the outstanding guest
    /// render ticket (offer `receive` over a pipe, bounded
    /// read) and supply them through the core. Refuses
    /// whole when there is no selection, no ticket, or the
    /// read is malformed/oversize.
    pub fn fetch_and_supply(&mut self) -> Result<usize> {
        let offer = self
            .state
            .selection
            .clone()
            .ok_or(Error::Arm("no host selection to receive from"))?;
        // Receive the MIME the outstanding ticket names:
        // uri-list for CF_HDROP, text otherwise. No ticket
        // or MIME not offered = refuse whole, no receive.
        let ticket = self
            .state
            .clip
            .pending_ticket()
            .ok_or(Error::NoPendingRender)?;
        let want = match ticket.format {
            Format::UnicodeText => MIME_UTF8,
            Format::Text => MIME_PLAIN,
            Format::Hdrop => MIME_URI_LIST,
            _ => return Err(Error::NoPendingRender),
        };
        if !self.state.selection_mimes.iter().any(|m| m == want) {
            return Err(Error::UnknownMime);
        }
        let mime = want;
        let (mut read_end, write_end) =
            UnixStream::pair().map_err(|_| Error::Arm("pipe creation failed"))?;
        read_end
            .set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(|_| Error::Arm("pipe timeout setup failed"))?;
        offer.receive(mime.to_string(), write_end.as_fd());
        drop(write_end);
        self.conn
            .flush()
            .map_err(|_| Error::Arm("Wayland flush failed"))?;
        let mut bytes = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match read_end.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    bytes.extend_from_slice(&buf[..n]);
                    if bytes.len() > MAX_RENDER_BYTES {
                        return Err(Error::OversizePayload {
                            len: bytes.len(),
                            cap: MAX_RENDER_BYTES,
                        });
                    }
                }
                Err(_) => return Err(Error::Arm("reading host selection pipe failed")),
            }
        }
        let user = self.state.user.clone();
        self.state
            .bridge
            .host_supply(&mut self.state.clip, self.state.session, &user, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_fails_closed_without_compositor() {
        // Container has no compositor: WAYLAND_DISPLAY unset
        // or pointing nowhere must be an honest error, never
        // a fake established host. If a compositor somehow
        // exists, bind success still reports established=false.
        match WaylandHost::connect(1, "mikal") {
            Ok(host) => assert!(!host.established()),
            Err(e) => {
                let msg = e.to_string();
                assert!(msg.contains("fail closed"), "{msg}");
            }
        }
        // Session 0 refused by the membrane before any bind.
        assert!(matches!(
            WaylandHost::connect(0, "mikal"),
            Err(Error::Seat(seat_clipboard::Error::BadSession(0)))
        ));
    }
}
