//! Device objects, IRPs, and the PnP manager — the hosted core's I/O
//! surface, built on the object manager (crate::ob).
//!
//! A device object is an object-manager object of type Device, named
//! under `\Device\`; its driver is a Driver object under `\Driver\`.
//! A device stack is a chain of attached_to links (filter on top,
//! physical device at the bottom). An IRP is allocated with one stack
//! location per device in the stack; IoCallDriver hands the IRP to each
//! device's dispatch routine in turn, top down; IoCompleteRequest runs
//! the completion routines back up, bottom first. The PnP manager sends
//! IRP_MJ_PNP IRPs (START_DEVICE / QUERY_REMOVE_DEVICE / REMOVE_DEVICE /
//! ...) and transitions every device in the stack on success. Resources
//! for START_DEVICE are stubbed to sane values (stub_resources) — real
//! resource assignment comes later.
//!
//! Minimal on purpose: no DPCs, no IRQL, no interrupt objects yet. Those
//! come after the hosted core can load a driver at all.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::ob::{manager, Handle, Object, ObjectData, ObjectManager, ObjectType};
use crate::sud::{
    STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_PARAMETER,
    STATUS_NO_SUCH_DEVICE, STATUS_OBJECT_TYPE_MISMATCH, STATUS_SUCCESS,
};

// ------------------------------------------------------------ major functions

pub const IRP_MJ_CREATE: u8 = 0x00;
pub const IRP_MJ_CREATE_NAMED_PIPE: u8 = 0x01;
pub const IRP_MJ_CLOSE: u8 = 0x02;
pub const IRP_MJ_READ: u8 = 0x03;
pub const IRP_MJ_WRITE: u8 = 0x04;
pub const IRP_MJ_QUERY_INFORMATION: u8 = 0x05;
pub const IRP_MJ_SET_INFORMATION: u8 = 0x06;
pub const IRP_MJ_QUERY_EA: u8 = 0x07;
pub const IRP_MJ_SET_EA: u8 = 0x08;
pub const IRP_MJ_FLUSH_BUFFERS: u8 = 0x09;
pub const IRP_MJ_QUERY_VOLUME_INFORMATION: u8 = 0x0a;
pub const IRP_MJ_SET_VOLUME_INFORMATION: u8 = 0x0b;
pub const IRP_MJ_DIRECTORY_CONTROL: u8 = 0x0c;
pub const IRP_MJ_FILE_SYSTEM_CONTROL: u8 = 0x0d;
pub const IRP_MJ_DEVICE_CONTROL: u8 = 0x0e;
pub const IRP_MJ_INTERNAL_DEVICE_CONTROL: u8 = 0x0f;
pub const IRP_MJ_SHUTDOWN: u8 = 0x10;
pub const IRP_MJ_LOCK_CONTROL: u8 = 0x11;
pub const IRP_MJ_CLEANUP: u8 = 0x12;
pub const IRP_MJ_CREATE_MAILSLOT: u8 = 0x13;
pub const IRP_MJ_QUERY_SECURITY: u8 = 0x14;
pub const IRP_MJ_SET_SECURITY: u8 = 0x15;
pub const IRP_MJ_POWER: u8 = 0x16;
pub const IRP_MJ_SYSTEM_CONTROL: u8 = 0x17;
pub const IRP_MJ_DEVICE_CHANGE: u8 = 0x18;
pub const IRP_MJ_QUERY_QUOTA: u8 = 0x19;
pub const IRP_MJ_SET_QUOTA: u8 = 0x1a;
pub const IRP_MJ_PNP: u8 = 0x1b;
pub const IRP_MJ_MAXIMUM_FUNCTION: u8 = 0x1b;
/// Number of dispatch slots (0..=IRP_MJ_MAXIMUM_FUNCTION).
pub const IRP_MJ_COUNT: usize = 28;

// ------------------------------------------------------------ PnP minor functions

pub const IRP_MN_START_DEVICE: u8 = 0x00;
pub const IRP_MN_QUERY_REMOVE_DEVICE: u8 = 0x01;
pub const IRP_MN_REMOVE_DEVICE: u8 = 0x02;
pub const IRP_MN_CANCEL_REMOVE_DEVICE: u8 = 0x03;
pub const IRP_MN_STOP_DEVICE: u8 = 0x04;
pub const IRP_MN_QUERY_STOP_DEVICE: u8 = 0x05;
pub const IRP_MN_CANCEL_STOP_DEVICE: u8 = 0x06;
pub const IRP_MN_QUERY_DEVICE_RELATIONS: u8 = 0x07;

// ------------------------------------------------------------ device types

pub const FILE_DEVICE_UNKNOWN: u32 = 0x0000_0022;

// ------------------------------------------------------------ PnP state

/// PnP state of one device object. Transitions are driven by the PnP
/// manager after a successful IRP_MJ_PNP IRP runs down the stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PnpState {
    NotStarted,
    Started,
    StopPending,
    Stopped,
    RemovePending,
    Removed,
}

impl PnpState {
    pub fn name(&self) -> &'static str {
        match self {
            PnpState::NotStarted => "NotStarted",
            PnpState::Started => "Started",
            PnpState::StopPending => "StopPending",
            PnpState::Stopped => "Stopped",
            PnpState::RemovePending => "RemovePending",
            PnpState::Removed => "Removed",
        }
    }
}

// ------------------------------------------------------------ resources

/// Assigned resources for a started device. Stubbed to sane values for
/// now (stub_resources) — real assignment comes later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceResources {
    pub irq: u32,
    pub io_port_base: u64,
    pub io_port_len: u64,
    pub mem_base: u64,
    pub mem_len: u64,
}

/// Sane stub resources: IRQ 11, one 8-byte I/O port range, one 4 KiB
/// MMIO range. Enough for a driver to load against; not real hardware.
pub fn stub_resources() -> DeviceResources {
    DeviceResources {
        irq: 11,
        io_port_base: 0x3f8,
        io_port_len: 8,
        mem_base: 0xF000_0000,
        mem_len: 0x1000,
    }
}

// ------------------------------------------------------------ device state

/// A dispatch routine: handles one IRP for one device. Returns the
/// NTSTATUS of the IRP. A routine either completes the IRP itself
/// (IoCompleteRequest) or passes it down (IoCallDriver on the device
/// below). The routine is a plain fn pointer so it can be stored in the
/// object-manager payload with no captures.
pub type DispatchFn = fn(&mut IoManager, &mut ObjectManager, &mut Irp) -> u64;

/// A completion routine: runs when the IRP completes back up past the
/// stack location it was set on. Receives the IRP, the index of that
/// stack location, and the context given at set time. Returns true to
/// keep completing upward, false to stop (STATUS_MORE_PROCESSING_REQUIRED).
pub type CompletionFn = fn(&mut Irp, usize, u64) -> bool;

/// Per-device-object state, stored as ObjectData::Device in the object
/// manager. The driver is the Driver object that created the device;
/// attached_to is the device below in the stack (None = bottom);
/// dispatch is the major-function table; pnp_state/resources are the
/// PnP manager's bookkeeping.
#[derive(Debug)]
pub struct DeviceState {
    pub driver: Option<Arc<Object>>,
    pub device_type: u32,
    pub characteristics: u32,
    pub flags: u32,
    pub attached_to: Option<Arc<Object>>,
    pub dispatch: [Option<DispatchFn>; IRP_MJ_COUNT],
    pub pnp_state: PnpState,
    pub resources: Option<DeviceResources>,
    /// Guest dispatch: the guest DRIVER_OBJECT / DEVICE_OBJECT addresses
    /// for a genuine driver (dxgkrnl). Non-zero => the dispatcher routes
    /// IRPs for this device to the genuine dispatch via the bridge in
    /// ntshim_impl (call_driver itself stays Rust-only: the bridge must
    /// run without the object-manager lock held, or the shim's Io*
    /// functions deadlock re-locking it).
    pub guest_driver_object: u64,
    pub guest_device_object: u64,
}

impl DeviceState {
    pub fn new(driver: Option<Arc<Object>>, device_type: u32, characteristics: u32) -> DeviceState {
        DeviceState {
            driver,
            device_type,
            characteristics,
            flags: 0,
            attached_to: None,
            dispatch: [None; IRP_MJ_COUNT],
            pnp_state: PnpState::NotStarted,
            resources: None,
            guest_driver_object: 0,
            guest_device_object: 0,
        }
    }
}

/// Run `f` on a device object's state. None if the object is not a
/// Device object. The object's data lock is held only while `f` runs.
fn with_device_state<R>(obj: &Arc<Object>, f: impl FnOnce(&mut DeviceState) -> R) -> Option<R> {
    let mut data = obj.data.lock().unwrap();
    match &mut *data {
        ObjectData::Device { state } => Some(f(state)),
        _ => None,
    }
}

/// Set the guest driver/device addresses for a device (genuine driver).
pub fn set_guest_device(device: &Arc<Object>, guest_driver_object: u64, guest_device_object: u64) -> u64 {
    match with_device_state(device, |s| {
        s.guest_driver_object = guest_driver_object;
        s.guest_device_object = guest_device_object;
    }) {
        Some(()) => STATUS_SUCCESS,
        None => STATUS_OBJECT_TYPE_MISMATCH,
    }
}

/// The guest DEVICE_OBJECT address for a device (0 if none).
pub fn guest_device_object(device: &Arc<Object>) -> u64 {
    with_device_state(device, |s| s.guest_device_object).unwrap_or(0)
}

/// (guest_driver_object, guest_device_object) for a device.
pub fn guest_addrs(device: &Arc<Object>) -> (u64, u64) {
    with_device_state(device, |s| (s.guest_driver_object, s.guest_device_object)).unwrap_or((0, 0))
}

// ------------------------------------------------------------ IRP

/// Per-IRP parameters. Only the PnP variant is used so far; the rest
/// are the shape the dispatch routines will need next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrpParameters {
    None,
    Pnp { resources: Option<DeviceResources> },
    ReadWrite { length: u64, offset: u64 },
    DeviceControl { code: u32 },
}

/// One stack location: the per-device view of the IRP. `device` is the
/// device this location was dispatched to; `completion` runs when the
/// IRP completes back up past this location.
#[derive(Debug)]
pub struct IoStackLocation {
    pub major_function: u8,
    pub minor_function: u8,
    pub device: Option<Arc<Object>>,
    pub completion: Option<CompletionFn>,
    pub context: u64,
}

impl IoStackLocation {
    fn new() -> IoStackLocation {
        IoStackLocation {
            major_function: 0,
            minor_function: 0,
            device: None,
            completion: None,
            context: 0,
        }
    }
}

/// An I/O request packet. `stack` has one location per device in the
/// stack; `current` is the index of the location being dispatched
/// (starts at stack.len(), i.e. above the top — IoCallDriver decrements
/// before dispatching). `trace` is the test-visible log of dispatch and
/// completion in order; `completed` is set by IoCompleteRequest.
#[derive(Debug)]
pub struct Irp {
    pub major_function: u8,
    pub minor_function: u8,
    pub status: u64,
    pub information: u64,
    pub parameters: IrpParameters,
    pub stack: Vec<IoStackLocation>,
    pub current: usize,
    pub trace: Vec<String>,
    pub completed: bool,
    /// The ob handle this IRP was opened with (file-object map key).
    pub handle: u64,
    /// Device-control buffers (guest addresses) + lengths.
    pub input_buffer: u64,
    pub input_len: u64,
    pub output_buffer: u64,
    pub output_len: u64,
    /// Caller IoStatusBlock + UserEvent (guest addresses, 0 = none).
    pub user_iosb: u64,
    pub user_event: u64,
}

impl Irp {
    /// Allocate an IRP with `stack_size` locations, all empty.
    pub fn allocate(stack_size: usize, major: u8, minor: u8) -> Irp {
        Irp {
            major_function: major,
            minor_function: minor,
            status: STATUS_SUCCESS,
            information: 0,
            parameters: IrpParameters::None,
            stack: (0..stack_size).map(|_| IoStackLocation::new()).collect(),
            current: stack_size,
            trace: Vec::new(),
            completed: false,
            handle: 0,
            input_buffer: 0,
            input_len: 0,
            output_buffer: 0,
            output_len: 0,
            user_iosb: 0,
            user_event: 0,
        }
    }
}

// ------------------------------------------------------------ IoManager

/// The I/O manager: device objects, IRP dispatch, and PnP. All device
/// state lives in the object manager (ObjectData::Device); this struct
/// is the API surface, holding no state of its own yet.
#[derive(Debug, Default)]
pub struct IoManager;

impl IoManager {
    pub fn new() -> IoManager {
        IoManager
    }

    /// Create the I/O namespace: the `\Device` and `\Driver`
    /// directories. Idempotent — a second call collides on the existing
    /// names and leaves them alone. Mirrors reg::init_registry.
    /// Namespace roots are permanent (like the registry roots): they
    /// survive the last handle closing. Their handles are closed at
    /// once so the handle table does not leak.
    pub fn init_io_namespace(&mut self, ob: &mut ObjectManager) {
        for dir in ["\\\\Device", "\\\\Driver"] {
            if let Ok((h, obj)) = ob.create_object(
                ObjectType::Directory,
                Some(dir),
                ObjectData::Directory {
                    children: HashMap::new(),
                },
            ) {
                obj.permanent.store(true, Ordering::Relaxed);
                let _ = ob.close_handle(h);
            }
        }
    }

    /// Create the I/O namespace in the process-wide manager (dispatcher
    /// use). Call once at boot, before any guest code runs.
    pub fn init_io() {
        let mut mgr = manager().lock().unwrap();
        IoManager::new().init_io_namespace(&mut mgr);
    }

    /// IoCreateDevice: create a Device object named `\Device\<name>`
    /// (unnamed if `name` is None) owned by the Driver object
    /// `\Driver\<driver_name>` (created first if it does not exist; the
    /// driver object is permanent, like the registry hive roots, and its
    /// handle is closed at once — the object stays in the directory).
    /// Returns the new handle and the device object.
    pub fn create_device(
        &mut self,
        ob: &mut ObjectManager,
        name: Option<&str>,
        driver_name: &str,
        device_type: u32,
        characteristics: u32,
    ) -> Result<(Handle, Arc<Object>), u64> {
        self.init_io_namespace(ob);
        let driver_path = format!("\\\\Driver\\\\{}", driver_name);
        let driver = match ob.open_by_name(&driver_path) {
            Ok((h, obj)) => {
                let _ = ob.close_handle(h);
                if obj.ty != ObjectType::Driver {
                    return Err(STATUS_OBJECT_TYPE_MISMATCH);
                }
                obj
            }
            Err(_) => {
                let (h, obj) =
                    ob.create_object(ObjectType::Driver, Some(&driver_path), ObjectData::None)?;
                obj.permanent.store(true, Ordering::Relaxed);
                let _ = ob.close_handle(h);
                obj
            }
        };
        let full_name = name.map(|n| format!("\\\\Device\\\\{}", n));
        let state = DeviceState::new(Some(driver), device_type, characteristics);
        ob.create_object(
            ObjectType::Device,
            full_name.as_deref(),
            ObjectData::Device { state },
        )
    }

    /// IoDeleteDevice: detach the device from its stack and remove it
    /// from the directory. Handles to it still close normally; the object
    /// is freed once the caller drops its own Arc. A device with another
    /// device attached on top of it must be detached from above first —
    /// this only clears the link below (the reverse lookup does not exist
    /// yet), so callers delete top-down.
    pub fn delete_device(&mut self, ob: &mut ObjectManager, device: &Arc<Object>) -> u64 {
        if device.ty != ObjectType::Device {
            return STATUS_OBJECT_TYPE_MISMATCH;
        }
        with_device_state(device, |s| s.attached_to = None);
        ob.delete_object(device);
        STATUS_SUCCESS
    }

    /// IoAttachDevice: attach `source` on top of `target` (source's
    /// attached_to becomes target). Returns the target — the device the
    /// source is now attached above. Attaching a device to itself is
    /// STATUS_INVALID_PARAMETER.
    pub fn attach_device(
        &mut self,
        source: &Arc<Object>,
        target: &Arc<Object>,
    ) -> Result<Arc<Object>, u64> {
        if source.ty != ObjectType::Device || target.ty != ObjectType::Device {
            return Err(STATUS_OBJECT_TYPE_MISMATCH);
        }
        if Arc::ptr_eq(source, target) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        with_device_state(source, |s| s.attached_to = Some(target.clone()));
        Ok(target.clone())
    }

    /// IoDetachDevice: clear `source`'s link to the device below.
    pub fn detach_device(&mut self, source: &Arc<Object>) -> u64 {
        if source.ty != ObjectType::Device {
            return STATUS_OBJECT_TYPE_MISMATCH;
        }
        with_device_state(source, |s| s.attached_to = None);
        STATUS_SUCCESS
    }

    /// Set one major-function dispatch routine on a device.
    pub fn set_dispatch(&mut self, device: &Arc<Object>, major: u8, f: DispatchFn) -> u64 {
        if device.ty != ObjectType::Device {
            return STATUS_OBJECT_TYPE_MISMATCH;
        }
        if major > IRP_MJ_MAXIMUM_FUNCTION {
            return STATUS_INVALID_PARAMETER;
        }
        match with_device_state(device, |s| s.dispatch[major as usize] = Some(f)) {
            Some(()) => STATUS_SUCCESS,
            None => STATUS_OBJECT_TYPE_MISMATCH,
        }
    }

    /// Install the default dispatch routine for every major function on
    /// a device (filter-style: log, set completion, pass down).
    pub fn install_default_dispatch(&mut self, device: &Arc<Object>) -> u64 {
        if device.ty != ObjectType::Device {
            return STATUS_OBJECT_TYPE_MISMATCH;
        }
        for major in 0..=IRP_MJ_MAXIMUM_FUNCTION {
            let s = self.set_dispatch(device, major, default_dispatch);
            if s != STATUS_SUCCESS {
                return s;
            }
        }
        STATUS_SUCCESS
    }

    /// Number of devices in the stack whose top is `device` (the chain
    /// length following attached_to). Capped at 64 steps so a corrupt
    /// attach cycle cannot loop forever.
    pub fn stack_depth(&self, device: &Arc<Object>) -> usize {
        let mut depth = 1;
        let mut cur = device.clone();
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 64 {
                break;
            }
            let next = with_device_state(&cur, |s| s.attached_to.clone()).flatten();
            match next {
                Some(d) => {
                    depth += 1;
                    cur = d;
                }
                None => break,
            }
        }
        depth
    }

    /// IoCallDriver: hand the IRP to `device`'s dispatch routine for the
    /// IRP's major function. The stack location for this device is the
    /// one at the current index (decremented first). A device with no
    /// dispatch routine for the major function completes the IRP with
    /// STATUS_INVALID_DEVICE_REQUEST, like NT.
    pub fn call_driver(
        &mut self,
        ob: &mut ObjectManager,
        device: &Arc<Object>,
        irp: &mut Irp,
    ) -> u64 {
        if device.ty != ObjectType::Device {
            irp.status = STATUS_OBJECT_TYPE_MISMATCH;
            return irp.status;
        }
        if irp.major_function > IRP_MJ_MAXIMUM_FUNCTION {
            irp.status = STATUS_INVALID_DEVICE_REQUEST;
            return self.complete_request(irp);
        }
        if irp.current == 0 {
            // No stack locations left: nothing below to dispatch to.
            irp.status = STATUS_INVALID_DEVICE_REQUEST;
            return self.complete_request(irp);
        }
        irp.current -= 1;
        {
            let loc = &mut irp.stack[irp.current];
            loc.device = Some(device.clone());
            loc.major_function = irp.major_function;
            loc.minor_function = irp.minor_function;
        }
        let dispatch =
            with_device_state(device, |s| s.dispatch[irp.major_function as usize]).flatten();
        match dispatch {
            Some(f) => f(self, ob, irp),
            None => {
                irp.status = STATUS_INVALID_DEVICE_REQUEST;
                self.complete_request(irp)
            }
        }
    }

    /// IoCompleteRequest: mark the IRP completed and run the completion
    /// routines from the current stack location upward (bottom first).
    /// A routine returning false stops completion (STATUS_MORE_
    /// PROCESSING_REQUIRED). Returns the IRP's final status.
    pub fn complete_request(&mut self, irp: &mut Irp) -> u64 {
        irp.completed = true;
        let mut i = irp.current;
        while i < irp.stack.len() {
            let (routine, context) = {
                let loc = &irp.stack[i];
                (loc.completion, loc.context)
            };
            if let Some(r) = routine {
                if !r(irp, i, context) {
                    break;
                }
            }
            i += 1;
        }
        irp.status
    }

    /// IoSetCompletionRoutine: set the completion routine (and context)
    /// on the stack location currently being dispatched — the caller's
    /// own location, so it runs when the IRP completes back up to it.
    pub fn set_completion_routine(
        &mut self,
        irp: &mut Irp,
        routine: CompletionFn,
        context: u64,
    ) -> u64 {
        if irp.current >= irp.stack.len() {
            return STATUS_INVALID_PARAMETER;
        }
        let loc = &mut irp.stack[irp.current];
        loc.completion = Some(routine);
        loc.context = context;
        STATUS_SUCCESS
    }

    /// PnP manager: send an IRP_MJ_PNP IRP with the given minor function
    /// down the stack whose top is `device`. On success, every device in
    /// the stack takes the state transition for that minor function
    /// (START_DEVICE stores the resources; REMOVE_DEVICE clears them).
    /// A removed device is gone: no PnP IRP reaches it
    /// (STATUS_NO_SUCH_DEVICE). Unknown minor functions run down the
    /// stack but change no state.
    pub fn send_pnp_irp(
        &mut self,
        ob: &mut ObjectManager,
        device: &Arc<Object>,
        minor: u8,
        resources: Option<DeviceResources>,
    ) -> u64 {
        if device.ty != ObjectType::Device {
            return STATUS_OBJECT_TYPE_MISMATCH;
        }
        if self.pnp_state(device) == Some(PnpState::Removed) {
            return STATUS_NO_SUCH_DEVICE;
        }
        let depth = self.stack_depth(device);
        let mut irp = Irp::allocate(depth, IRP_MJ_PNP, minor);
        irp.parameters = IrpParameters::Pnp {
            resources: resources.clone(),
        };
        let status = self.call_driver(ob, device, &mut irp);
        if status != STATUS_SUCCESS {
            return status;
        }
        let new_state = match minor {
            IRP_MN_START_DEVICE => Some(PnpState::Started),
            IRP_MN_QUERY_REMOVE_DEVICE => Some(PnpState::RemovePending),
            IRP_MN_CANCEL_REMOVE_DEVICE => Some(PnpState::Started),
            IRP_MN_REMOVE_DEVICE => Some(PnpState::Removed),
            IRP_MN_QUERY_STOP_DEVICE => Some(PnpState::StopPending),
            IRP_MN_CANCEL_STOP_DEVICE => Some(PnpState::Started),
            IRP_MN_STOP_DEVICE => Some(PnpState::Stopped),
            _ => None,
        };
        if let Some(state) = new_state {
            let mut cur = Some(device.clone());
            let mut guard = 0;
            while let Some(dev) = cur {
                guard += 1;
                if guard > 64 {
                    break;
                }
                let next = with_device_state(&dev, |s| {
                    s.pnp_state = state;
                    if minor == IRP_MN_START_DEVICE {
                        s.resources = resources.clone();
                    } else if minor == IRP_MN_REMOVE_DEVICE {
                        s.resources = None;
                    }
                    s.attached_to.clone()
                })
                .flatten();
                cur = next;
            }
        }
        status
    }

    /// PnP state of a device, if it is a Device object.
    pub fn pnp_state(&self, device: &Arc<Object>) -> Option<PnpState> {
        with_device_state(device, |s| s.pnp_state)
    }

    /// Resources stored on a device by the last successful
    /// START_DEVICE (None if none stored or not a Device object).
    pub fn resources(&self, device: &Arc<Object>) -> Option<DeviceResources> {
        with_device_state(device, |s| s.resources.clone()).flatten()
    }

    /// The device below `device` in the stack, if any.
    pub fn attached_to(&self, device: &Arc<Object>) -> Option<Arc<Object>> {
        with_device_state(device, |s| s.attached_to.clone()).flatten()
    }
}

// ------------------------------------------------------------ default routines

/// Name of the device at the IRP's current stack location, for the trace.
fn current_device_name(irp: &Irp) -> String {
    if irp.current < irp.stack.len() {
        if let Some(dev) = &irp.stack[irp.current].device {
            return dev.name.clone().unwrap_or_else(|| "?".to_string());
        }
    }
    "?".to_string()
}

/// Default dispatch routine (filter-style): log the dispatch, set the
/// default completion routine on this location, and pass the IRP to the
/// device below; the bottom device completes it with STATUS_SUCCESS.
pub fn default_dispatch(io: &mut IoManager, ob: &mut ObjectManager, irp: &mut Irp) -> u64 {
    let name = current_device_name(irp);
    irp.trace.push(format!(
        "{} dispatch major={:#04x} minor={:#04x}",
        name, irp.major_function, irp.minor_function
    ));
    io.set_completion_routine(irp, default_completion, 0);
    let below = match irp
        .stack
        .get(irp.current)
        .and_then(|l| l.device.as_ref())
    {
        Some(dev) => with_device_state(dev, |s| s.attached_to.clone()).flatten(),
        None => None,
    };
    match below {
        Some(dev) => io.call_driver(ob, &dev, irp),
        None => {
            irp.status = STATUS_SUCCESS;
            io.complete_request(irp)
        }
    }
}

/// Default completion routine: log and keep completing upward.
pub fn default_completion(irp: &mut Irp, location: usize, _context: u64) -> bool {
    let name = irp
        .stack
        .get(location)
        .and_then(|l| l.device.as_ref())
        .and_then(|d| d.name.clone())
        .unwrap_or_else(|| "?".to_string());
    irp.trace.push(format!("{} complete", name));
    true
}
