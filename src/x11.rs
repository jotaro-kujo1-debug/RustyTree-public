//! X11/Xwayland host-window backend.
//!
//! Xlib is loaded at runtime so headless hosts and Wayland-only builds do not
//! acquire a link-time dependency on libX11. On a Wayland desktop this connects
//! to Xwayland through DISPLAY.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CString};
use std::ptr;
use std::sync::{Mutex, OnceLock};

use crate::ob::Handle;

const RTLD_NOW: c_int = 2;
const Z_PIXMAP: c_int = 2;
const LSB_FIRST: c_int = 0;
const CLIENT_MESSAGE: c_int = 33;
const EXPOSE: c_int = 12;
const EXPOSURE_MASK: c_long = 1 << 15;
const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
const KEY_PRESS_MASK: c_long = 1;
const KEY_RELEASE_MASK: c_long = 1 << 1;
const BUTTON_PRESS_MASK: c_long = 1 << 2;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const POINTER_MOTION_MASK: c_long = 1 << 6;

#[repr(C)]
struct Visual {
    ext_data: *mut c_void,
    visual_id: c_ulong,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    bits_per_rgb: c_int,
    map_entries: c_int,
}

#[repr(C)]
struct XImage {
    width: c_int,
    height: c_int,
    xoffset: c_int,
    format: c_int,
    data: *mut c_char,
    byte_order: c_int,
    bitmap_unit: c_int,
    bitmap_bit_order: c_int,
    bitmap_pad: c_int,
    depth: c_int,
    bytes_per_line: c_int,
    bits_per_pixel: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    obdata: *mut c_void,
    functions: [*mut c_void; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    message_type: c_ulong,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XExposeEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    count: c_int,
}

#[repr(C)]
union XEvent {
    type_: c_int,
    pad: [c_long; 24],
    client: XClientMessageEvent,
    expose: XExposeEvent,
}

#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

type XOpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type XCloseDisplay = unsafe extern "C" fn(*mut c_void) -> c_int;
type XDefaultScreen = unsafe extern "C" fn(*mut c_void) -> c_int;
type XRootWindow = unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong;
type XDefaultVisual = unsafe extern "C" fn(*mut c_void, c_int) -> *mut Visual;
type XDefaultDepth = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type XCreateSimpleWindow = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_uint,
    c_ulong,
    c_ulong,
) -> c_ulong;
type XStoreName = unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char) -> c_int;
type XSelectInput = unsafe extern "C" fn(*mut c_void, c_ulong, c_long) -> c_int;
type XCreateGc = unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, *mut c_void) -> *mut c_void;
type XFreeGc = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
type XMapRaised = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type XUnmapWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type XDestroyWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type XMoveResizeWindow =
    unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int;
type XInternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
type XSetWmProtocols =
    unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_ulong, c_int) -> c_int;
type XCreateImage = unsafe extern "C" fn(
    *mut c_void,
    *mut Visual,
    c_uint,
    c_int,
    c_int,
    *mut c_char,
    c_uint,
    c_uint,
    c_int,
    c_int,
) -> *mut XImage;
type XPutImage = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_void,
    *mut XImage,
    c_int,
    c_int,
    c_int,
    c_int,
    c_uint,
    c_uint,
) -> c_int;
type XFlush = unsafe extern "C" fn(*mut c_void) -> c_int;
type XSync = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type XPending = unsafe extern "C" fn(*mut c_void) -> c_int;
type XNextEvent = unsafe extern "C" fn(*mut c_void, *mut XEvent) -> c_int;
type XFree = unsafe extern "C" fn(*mut c_void) -> c_int;

struct X11Api {
    library: usize,
    open_display: XOpenDisplay,
    close_display: XCloseDisplay,
    default_screen: XDefaultScreen,
    root_window: XRootWindow,
    default_visual: XDefaultVisual,
    default_depth: XDefaultDepth,
    create_simple_window: XCreateSimpleWindow,
    store_name: XStoreName,
    select_input: XSelectInput,
    create_gc: XCreateGc,
    free_gc: XFreeGc,
    map_raised: XMapRaised,
    unmap_window: XUnmapWindow,
    destroy_window: XDestroyWindow,
    move_resize_window: XMoveResizeWindow,
    intern_atom: XInternAtom,
    set_wm_protocols: XSetWmProtocols,
    create_image: XCreateImage,
    put_image: XPutImage,
    flush: XFlush,
    sync: XSync,
    pending: XPending,
    next_event: XNextEvent,
    free: XFree,
}

impl X11Api {
    unsafe fn load() -> Result<Self, String> {
        let name = CString::new("libX11.so.6").unwrap();
        let library = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        if library.is_null() {
            return Err("x11: libX11.so.6 is unavailable".into());
        }

        macro_rules! symbol {
            ($symbol:literal, $ty:ty) => {{
                let name = CString::new($symbol).unwrap();
                let address = unsafe { dlsym(library, name.as_ptr()) };
                if address.is_null() {
                    unsafe { dlclose(library) };
                    return Err(format!("x11: libX11 is missing {}", $symbol));
                }
                unsafe { std::mem::transmute::<*mut c_void, $ty>(address) }
            }};
        }

        Ok(Self {
            library: library as usize,
            open_display: symbol!("XOpenDisplay", XOpenDisplay),
            close_display: symbol!("XCloseDisplay", XCloseDisplay),
            default_screen: symbol!("XDefaultScreen", XDefaultScreen),
            root_window: symbol!("XRootWindow", XRootWindow),
            default_visual: symbol!("XDefaultVisual", XDefaultVisual),
            default_depth: symbol!("XDefaultDepth", XDefaultDepth),
            create_simple_window: symbol!("XCreateSimpleWindow", XCreateSimpleWindow),
            store_name: symbol!("XStoreName", XStoreName),
            select_input: symbol!("XSelectInput", XSelectInput),
            create_gc: symbol!("XCreateGC", XCreateGc),
            free_gc: symbol!("XFreeGC", XFreeGc),
            map_raised: symbol!("XMapRaised", XMapRaised),
            unmap_window: symbol!("XUnmapWindow", XUnmapWindow),
            destroy_window: symbol!("XDestroyWindow", XDestroyWindow),
            move_resize_window: symbol!("XMoveResizeWindow", XMoveResizeWindow),
            intern_atom: symbol!("XInternAtom", XInternAtom),
            set_wm_protocols: symbol!("XSetWMProtocols", XSetWmProtocols),
            create_image: symbol!("XCreateImage", XCreateImage),
            put_image: symbol!("XPutImage", XPutImage),
            flush: symbol!("XFlush", XFlush),
            sync: symbol!("XSync", XSync),
            pending: symbol!("XPending", XPending),
            next_event: symbol!("XNextEvent", XNextEvent),
            free: symbol!("XFree", XFree),
        })
    }
}

struct Surface {
    window: c_ulong,
    gc: usize,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    image: usize,
    pixels: Vec<u8>,
}

struct X11Client {
    api: X11Api,
    display: usize,
    root: c_ulong,
    visual: usize,
    depth: u32,
    wm_protocols: c_ulong,
    wm_delete_window: c_ulong,
    surfaces: HashMap<Handle, Surface>,
}

impl X11Client {
    fn connect() -> Result<Self, String> {
        if std::env::var_os("DISPLAY").is_none() {
            return Err("x11: DISPLAY is unset".into());
        }
        let api = unsafe { X11Api::load()? };
        let display = unsafe { (api.open_display)(ptr::null()) };
        if display.is_null() {
            unsafe { dlclose(api.library as *mut c_void) };
            return Err("x11: XOpenDisplay failed".into());
        }
        let screen = unsafe { (api.default_screen)(display) };
        let root = unsafe { (api.root_window)(display, screen) };
        let visual = unsafe { (api.default_visual)(display, screen) };
        if visual.is_null() {
            unsafe {
                (api.close_display)(display);
                dlclose(api.library as *mut c_void);
            }
            return Err("x11: XDefaultVisual failed".into());
        }
        let depth = unsafe { (api.default_depth)(display, screen) };
        if depth <= 0 {
            unsafe {
                (api.close_display)(display);
                dlclose(api.library as *mut c_void);
            }
            return Err(format!("x11: invalid default visual depth {}", depth));
        }
        let wm_protocols_name = CString::new("WM_PROTOCOLS").unwrap();
        let wm_delete_name = CString::new("WM_DELETE_WINDOW").unwrap();
        let wm_protocols =
            unsafe { (api.intern_atom)(display, wm_protocols_name.as_ptr(), 0) };
        let wm_delete_window =
            unsafe { (api.intern_atom)(display, wm_delete_name.as_ptr(), 0) };
        if wm_protocols == 0 || wm_delete_window == 0 {
            unsafe {
                (api.close_display)(display);
                dlclose(api.library as *mut c_void);
            }
            return Err("x11: failed to intern WM_PROTOCOLS atoms".into());
        }
        Ok(Self {
            api,
            display: display as usize,
            root,
            visual: visual as usize,
            depth: depth as u32,
            wm_protocols,
            wm_delete_window,
            surfaces: HashMap::new(),
        })
    }

    fn display(&self) -> *mut c_void {
        self.display as *mut c_void
    }

    fn show_surface(
        &mut self,
        hwnd: Handle,
        title: &str,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<u32, String> {
        if width <= 0 || height <= 0 {
            return Err(format!("x11: invalid window size {}x{}", width, height));
        }
        let title = CString::new(title.replace('\0', ""))
            .map_err(|e| format!("x11: invalid title: {}", e))?;
        let display = self.display();
        if let Some(surface) = self.surfaces.get_mut(&hwnd) {
            unsafe {
                (self.api.store_name)(display, surface.window, title.as_ptr());
                (self.api.move_resize_window)(
                    display,
                    surface.window,
                    x,
                    y,
                    width as u32,
                    height as u32,
                );
                (self.api.map_raised)(display, surface.window);
                (self.api.flush)(display);
            }
            surface.x = x;
            surface.y = y;
            return Ok(surface.window as u32);
        }

        let window = unsafe {
            (self.api.create_simple_window)(
                self.display(),
                self.root,
                x,
                y,
                width as u32,
                height as u32,
                0,
                0,
                0x00ff_ffff,
            )
        };
        if window == 0 {
            return Err("x11: XCreateSimpleWindow failed".into());
        }
        let input_mask = EXPOSURE_MASK
            | STRUCTURE_NOTIFY_MASK
            | KEY_PRESS_MASK
            | KEY_RELEASE_MASK
            | BUTTON_PRESS_MASK
            | BUTTON_RELEASE_MASK
            | POINTER_MOTION_MASK;
        unsafe {
            (self.api.store_name)(self.display(), window, title.as_ptr());
            (self.api.select_input)(self.display(), window, input_mask);
        }
        let mut delete_atom = self.wm_delete_window;
        let protocols_ok = unsafe {
            (self.api.set_wm_protocols)(self.display(), window, &mut delete_atom, 1)
        };
        if protocols_ok == 0 {
            unsafe { (self.api.destroy_window)(self.display(), window) };
            return Err("x11: XSetWMProtocols failed".into());
        }
        let gc = unsafe { (self.api.create_gc)(self.display(), window, 0, ptr::null_mut()) };
        if gc.is_null() {
            unsafe { (self.api.destroy_window)(self.display(), window) };
            return Err("x11: XCreateGC failed".into());
        }
        unsafe {
            (self.api.map_raised)(self.display(), window);
            (self.api.flush)(self.display());
            (self.api.sync)(self.display(), 0);
        }
        self.surfaces.insert(
            hwnd,
            Surface {
                window,
                gc: gc as usize,
                x,
                y,
                width: width as u32,
                height: height as u32,
                image: 0,
                pixels: Vec::new(),
            },
        );
        Ok(window as u32)
    }

    fn hide_surface(&mut self, hwnd: Handle) -> bool {
        let Some(surface) = self.surfaces.get(&hwnd) else {
            return false;
        };
        unsafe {
            (self.api.unmap_window)(self.display(), surface.window);
            (self.api.flush)(self.display());
        }
        true
    }

    fn destroy_surface(&mut self, hwnd: Handle) -> bool {
        let Some(surface) = self.surfaces.remove(&hwnd) else {
            return false;
        };
        unsafe {
            if surface.image != 0 {
                (self.api.free)(surface.image as *mut c_void);
            }
            (self.api.free_gc)(self.display(), surface.gc as *mut c_void);
            (self.api.destroy_window)(self.display(), surface.window);
            (self.api.flush)(self.display());
        }
        true
    }

    fn make_image(
        create_image: XCreateImage,
        free: XFree,
        display: *mut c_void,
        visual: *mut Visual,
        depth: u32,
        width: u32,
        height: u32,
    ) -> Result<(usize, Vec<u8>), String> {
        let image = unsafe {
            create_image(
                display,
                visual,
                depth,
                Z_PIXMAP,
                0,
                ptr::null_mut(),
                width,
                height,
                32,
                0,
            )
        };
        if image.is_null() {
            return Err("x11: XCreateImage failed".into());
        }
        let image_ref = unsafe { &mut *image };
        if image_ref.bytes_per_line <= 0
            || image_ref.bits_per_pixel <= 0
            || image_ref.bits_per_pixel % 8 != 0
        {
            unsafe { free(image as *mut c_void) };
            return Err("x11: unsupported XImage pixel layout".into());
        }
        let size = (image_ref.bytes_per_line as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| {
                unsafe { free(image as *mut c_void) };
                "x11: XImage size overflow".to_string()
            })?;
        image_ref.data = ptr::null_mut();
        Ok((image as usize, vec![0; size]))
    }

    fn present_bitmap(
        &mut self,
        hwnd: Handle,
        pixels: &[u8],
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        if width <= 0 || height <= 0 {
            return Err(format!("x11: invalid bitmap size {}x{}", width, height));
        }
        let needed = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "x11: bitmap size overflow".to_string())?;
        if pixels.len() < needed {
            return Err(format!(
                "x11: short bitmap buffer: {} < {}",
                pixels.len(),
                needed
            ));
        }
        let display = self.display();
        let visual = self.visual as *mut Visual;
        let depth = self.depth;
        let create_image = self.api.create_image;
        let free = self.api.free;
        let (window, gc, image_ptr) = {
            let surface = self
                .surfaces
                .get_mut(&hwnd)
                .ok_or_else(|| format!("x11: no window for HWND {:#x}", hwnd))?;
            if surface.width != width as u32 || surface.height != height as u32 {
                if surface.image != 0 {
                    unsafe { free(surface.image as *mut c_void) };
                    surface.image = 0;
                    surface.pixels.clear();
                }
                let (image, image_pixels) = Self::make_image(
                    create_image,
                    free,
                    display,
                    visual,
                    depth,
                    width as u32,
                    height as u32,
                )?;
                let image_ref = unsafe { &mut *(image as *mut XImage) };
                surface.pixels = image_pixels;
                image_ref.data = surface.pixels.as_mut_ptr() as *mut c_char;
                surface.image = image;
                surface.width = width as u32;
                surface.height = height as u32;
                unsafe {
                    (self.api.move_resize_window)(
                        display,
                        surface.window,
                        surface.x,
                        surface.y,
                        width as u32,
                        height as u32,
                    );
                }
            } else if surface.image == 0 {
                let (image, image_pixels) = Self::make_image(
                    create_image,
                    free,
                    display,
                    visual,
                    depth,
                    width as u32,
                    height as u32,
                )?;
                let image_ref = unsafe { &mut *(image as *mut XImage) };
                surface.pixels = image_pixels;
                image_ref.data = surface.pixels.as_mut_ptr() as *mut c_char;
                surface.image = image;
                surface.width = width as u32;
                surface.height = height as u32;
            }

            let image = unsafe { &mut *(surface.image as *mut XImage) };
            let bytes_per_pixel = (image.bits_per_pixel / 8) as usize;
            let stride = image.bytes_per_line as usize;
            if bytes_per_pixel == 0 || bytes_per_pixel > 4 {
                return Err(format!(
                    "x11: unsupported bits per pixel {}",
                    image.bits_per_pixel
                ));
            }
            let red_mask = image.red_mask as u64;
            let green_mask = image.green_mask as u64;
            let blue_mask = image.blue_mask as u64;
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let src = (y * width as usize + x) * 4;
                    let pixel = channel_to_mask(pixels[src + 2], red_mask)
                        | channel_to_mask(pixels[src + 1], green_mask)
                        | channel_to_mask(pixels[src], blue_mask);
                    let encoded = if image.byte_order == LSB_FIRST {
                        pixel.to_le_bytes()
                    } else {
                        pixel.to_be_bytes()
                    };
                    let dst = y * stride + x * bytes_per_pixel;
                    surface.pixels[dst..dst + bytes_per_pixel]
                        .copy_from_slice(&encoded[..bytes_per_pixel]);
                }
            }
            (
                surface.window,
                surface.gc as *mut c_void,
                surface.image as *mut XImage,
            )
        };
        unsafe {
            (self.api.put_image)(
                self.display(),
                window,
                gc,
                image_ptr,
                0,
                0,
                0,
                0,
                width as u32,
                height as u32,
            );
            (self.api.flush)(self.display());
        }
        Ok(())
    }

    fn pump_events(&mut self) -> Vec<Handle> {
        let mut close_requests = Vec::new();
        while unsafe { (self.api.pending)(self.display()) } > 0 {
            let mut event = XEvent { pad: [0; 24] };
            unsafe { (self.api.next_event)(self.display(), &mut event) };
            let event_type = unsafe { event.type_ };
            if event_type == CLIENT_MESSAGE {
                let client = unsafe { event.client };
                if client.message_type == self.wm_protocols
                    && client.data[0] as c_ulong == self.wm_delete_window
                {
                    if let Some((&hwnd, _)) = self
                        .surfaces
                        .iter()
                        .find(|(_, surface)| surface.window == client.window)
                    {
                        close_requests.push(hwnd);
                    }
                }
            } else if event_type == EXPOSE {
                let expose = unsafe { event.expose };
                if let Some(surface) = self
                    .surfaces
                    .values()
                    .find(|surface| surface.window == expose.window)
                {
                    if surface.image != 0 {
                        unsafe {
                            (self.api.put_image)(
                                self.display(),
                                surface.window,
                                surface.gc as *mut c_void,
                                surface.image as *mut XImage,
                                0,
                                0,
                                0,
                                0,
                                surface.width,
                                surface.height,
                            );
                            (self.api.flush)(self.display());
                        }
                    }
                }
            }
        }
        close_requests
    }
}

impl Drop for X11Client {
    fn drop(&mut self) {
        let hwnds: Vec<Handle> = self.surfaces.keys().copied().collect();
        for hwnd in hwnds {
            self.destroy_surface(hwnd);
        }
        unsafe {
            (self.api.close_display)(self.display());
            dlclose(self.api.library as *mut c_void);
        }
    }
}

fn channel_to_mask(channel: u8, mask: u64) -> u64 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_value = mask >> shift;
    (((channel as u64 * max_value + 127) / 255) << shift) & mask
}

#[cfg(test)]
mod tests {
    use super::channel_to_mask;

    #[test]
    fn converts_channels_to_visual_masks() {
        assert_eq!(channel_to_mask(255, 0x00ff_0000), 0x00ff_0000);
        assert_eq!(channel_to_mask(128, 0x0000_ff00), 0x0000_8000);
        assert_eq!(channel_to_mask(255, 0), 0);
    }
}

struct GlobalState {
    tried: bool,
    client: Option<X11Client>,
}

static GLOBAL: OnceLock<Mutex<GlobalState>> = OnceLock::new();

fn global() -> &'static Mutex<GlobalState> {
    GLOBAL.get_or_init(|| {
        Mutex::new(GlobalState {
            tried: false,
            client: None,
        })
    })
}

fn with_client<R>(f: impl FnOnce(&mut X11Client) -> R) -> Option<R> {
    let mut state = global().lock().unwrap();
    if !state.tried {
        state.tried = true;
        match X11Client::connect() {
            Ok(client) => state.client = Some(client),
            Err(error) => eprintln!("x11: backend unavailable: {}", error),
        }
    }
    state.client.as_mut().map(f)
}

pub fn available() -> bool {
    with_client(|_| ()).is_some()
}

pub fn show_surface(
    hwnd: Handle,
    title: &str,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<u32, String> {
    match with_client(|client| client.show_surface(hwnd, title, x, y, width, height)) {
        Some(result) => result,
        None => Err("x11: no X11/Xwayland display".into()),
    }
}

pub fn hide_surface(hwnd: Handle) -> bool {
    with_client(|client| client.hide_surface(hwnd)).unwrap_or(false)
}

pub fn destroy_surface(hwnd: Handle) -> bool {
    with_client(|client| client.destroy_surface(hwnd)).unwrap_or(false)
}

pub fn present_bitmap(
    hwnd: Handle,
    pixels: &[u8],
    width: i32,
    height: i32,
) -> Result<(), String> {
    match with_client(|client| client.present_bitmap(hwnd, pixels, width, height)) {
        Some(result) => result,
        None => Err("x11: no X11/Xwayland display".into()),
    }
}

pub fn pump_events() -> Vec<Handle> {
    with_client(X11Client::pump_events).unwrap_or_default()
}

pub fn surface_count() -> usize {
    with_client(|client| client.surfaces.len()).unwrap_or(0)
}

pub fn wait_presented(hwnd: Handle, _timeout_ms: i32) -> bool {
    with_client(|client| {
        unsafe { (client.api.sync)(client.display(), 0) };
        client.surfaces.contains_key(&hwnd)
    })
    .unwrap_or(false)
}
