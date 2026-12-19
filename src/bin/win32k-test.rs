//! win32k-test — proves the win32k window-object + message-queue core
//! with a real run.
//!
//! Gates:
//! 1. Register a class (duplicate name, any case, collides); create a
//!    window returns a valid HWND.
//! 2. The same HWND resolves by handle to the same Window object.
//! 3. Title, style, ex-style, rect, parent, show state stored.
//! 4. WM_CREATE posted on create, first in the queue.
//! 5. PostMessage then GetMessage returns messages in FIFO order with
//!    the right wParam/lParam; PeekMessage without remove leaves the
//!    message in place.
//! 6. Destroy posts WM_DESTROY and the HWND no longer resolves.
//! 7. Double-destroy (and destroying a bogus handle) fails cleanly
//!    with STATUS_INVALID_HANDLE — no panic.
//! 8. Empty queue: GetMessage and PeekMessage return STATUS_TIMEOUT,
//!    fast (not a hang). Creating under an unregistered class fails;
//!    ShowWindow posts WM_PAINT.
//!
//! Exit 0 = all gates PASS. Exit 1 = any FAIL.

use orakernel::ob::{manager, ObjectType};
use orakernel::sud::{STATUS_INVALID_HANDLE, STATUS_OBJECT_NAME_COLLISION, STATUS_TIMEOUT};
use orakernel::win32k::*;
use std::time::{Duration, Instant};

fn main() {
    let mut failures = 0;

    // Gate 1 — register class, duplicate collides, create returns HWND.
    let class = WindowClass {
        name: "TestWnd".to_string(),
        style: 0,
        wnd_proc: 0x140001000,
        instance: 0x140000000,
    };
    let g1a = register_class(class.clone()).is_ok();
    let g1dup = register_class(WindowClass {
        name: "testwnd".to_string(),
        ..class.clone()
    }) == Err(STATUS_OBJECT_NAME_COLLISION);
    let hwnd = create_window_ex(
        0,
        "TestWnd",
        "Hello Window",
        WS_OVERLAPPEDWINDOW,
        100,
        100,
        640,
        480,
        0,
        0x140000000,
        0x1234,
    );
    let g1b = hwnd.is_ok();
    let hwnd = hwnd.unwrap_or(0);
    let g1c = hwnd != 0;
    let g1ok = g1a && g1dup && g1b && g1c;
    println!(
        "[win32k-test] gate1 register + create window: hwnd={:#x} -> {}",
        hwnd,
        if g1ok { "PASS" } else { "FAIL" }
    );
    if !g1ok {
        failures += 1;
    }

    // Gate 2 — the same HWND resolves by handle to the same Window object.
    let obj = manager().lock().unwrap().reference_by_handle(hwnd);
    let g2a = obj.as_ref().map(|o| o.ty) == Some(ObjectType::Window);
    let g2b = obj.as_ref().map(|o| o.id()) == window_object(hwnd).ok().map(|o| o.id());
    // Drop the Arc explicitly: the object must not be kept alive past
    // the destroy gate by a test-side binding.
    drop(obj);
    let g2ok = g2a && g2b;
    println!(
        "[win32k-test] gate2 HWND resolves by handle to the Window object: {}",
        if g2ok { "PASS" } else { "FAIL" }
    );
    if !g2ok {
        failures += 1;
    }

    // Gate 3 — title, style, ex-style, rect, parent, show state stored.
    let st = window_state(hwnd);
    let g3ok = match &st {
        Some(s) => {
            s.title == "Hello Window"
                && s.class_name == "TestWnd"
                && s.style == WS_OVERLAPPEDWINDOW
                && s.ex_style == 0
                && s.x == 100
                && s.y == 100
                && s.width == 640
                && s.height == 480
                && s.parent == 0
                && !s.shown
        }
        None => false,
    };
    println!(
        "[win32k-test] gate3 title/style/rect stored: {:?} -> {}",
        st.map(|s| (s.title, s.style, s.x, s.y, s.width, s.height, s.shown)),
        if g3ok { "PASS" } else { "FAIL" }
    );
    if !g3ok {
        failures += 1;
    }

    // Gate 4 — WM_CREATE posted on create, first in the queue, lParam
    // carries the lpParam passed to CreateWindowEx.
    let g4a = get_message(0, 0, 0);
    let g4b = get_message(0, 0, 0);
    let g4c = get_message(0, 0, 0);
    let g4ok = matches!(g4a, Ok(m) if m.hwnd == hwnd && m.message == WM_NCCREATE)
        && matches!(g4b, Ok(m) if m.hwnd == hwnd && m.message == WM_NCCALCSIZE)
        && matches!(g4c, Ok(m) if m.hwnd == hwnd && m.message == WM_CREATE && m.l_param == 0x1234);
    println!(
        "[win32k-test] gate4 create lifecycle WM_NCCREATE/WM_NCCALCSIZE/WM_CREATE: {}",
        if g4ok { "PASS" } else { "FAIL" }
    );
    if !g4ok {
        failures += 1;
    }

    // Gate 5 — PostMessage/GetMessage FIFO with wParam/lParam; PeekMessage
    // without remove leaves the message in place.
    let p1 = post_message(hwnd, WM_USER + 1, 11, 101).is_ok();
    let p2 = post_message(hwnd, WM_USER + 2, 22, 202).is_ok();
    let p3 = post_message(hwnd, WM_USER + 3, 33, 303).is_ok();
    let peek = peek_message(0, 0, 0, false);
    let peek_ok = matches!(peek, Ok(m) if m.message == WM_USER + 1 && m.w_param == 11);
    let m1 = get_message(0, 0, 0);
    let m2 = get_message(0, 0, 0);
    let m3 = get_message(0, 0, 0);
    let g5ok = p1
        && p2
        && p3
        && peek_ok
        && matches!(m1, Ok(m) if m.message == WM_USER + 1 && m.w_param == 11 && m.l_param == 101 && m.hwnd == hwnd)
        && matches!(m2, Ok(m) if m.message == WM_USER + 2 && m.w_param == 22 && m.l_param == 202)
        && matches!(m3, Ok(m) if m.message == WM_USER + 3 && m.w_param == 33 && m.l_param == 303);
    println!(
        "[win32k-test] gate5 PostMessage/GetMessage FIFO + PeekMessage: {}",
        if g5ok { "PASS" } else { "FAIL" }
    );
    if !g5ok {
        failures += 1;
    }

    // Gate 6 — destroy posts WM_DESTROY and the HWND no longer resolves.
    let d = destroy_window(hwnd).is_ok();
    let wm_destroy = get_message(0, 0, 0);
    let g6a = d
        && matches!(wm_destroy, Ok(m) if m.message == WM_DESTROY && m.hwnd == hwnd);
    let g6b = manager()
        .lock()
        .unwrap()
        .reference_by_handle(hwnd)
        .is_none();
    let g6c = window_state(hwnd).is_none();
    let g6ok = g6a && g6b && g6c;
    println!(
        "[win32k-test] gate6 destroy posts WM_DESTROY, HWND no longer resolves: {}",
        if g6ok { "PASS" } else { "FAIL" }
    );
    if !g6ok {
        failures += 1;
    }

    // Gate 7 — double-destroy and bogus-handle destroy fail cleanly.
    let g7a = destroy_window(hwnd) == Err(STATUS_INVALID_HANDLE);
    let g7b = destroy_window(0x1000_9998) == Err(STATUS_INVALID_HANDLE);
    let g7c = post_message(hwnd, WM_USER, 0, 0) == Err(STATUS_INVALID_HANDLE);
    let g7ok = g7a && g7b && g7c;
    println!(
        "[win32k-test] gate7 double-destroy / bogus handle fails cleanly: {}",
        if g7ok { "PASS" } else { "FAIL" }
    );
    if !g7ok {
        failures += 1;
    }

    // Gate 8 — empty queue returns STATUS_TIMEOUT fast, not a hang;
    // unregistered class fails; ShowWindow posts WM_PAINT.
    let start = Instant::now();
    let g8a = get_message(0, 0, 0) == Err(STATUS_TIMEOUT);
    let g8b = peek_message(0, 0, 0, false) == Err(STATUS_TIMEOUT);
    let elapsed = start.elapsed();
    let g8c = elapsed < Duration::from_secs(1);
    let g8d = create_window_ex(0, "NoSuchClass", "x", 0, 0, 0, 10, 10, 0, 0, 0)
        == Err(orakernel::sud::STATUS_OBJECT_NAME_NOT_FOUND);
    let hwnd2 = create_window_ex(0, "TestWnd", "Second", WS_OVERLAPPED, 0, 0, 100, 100, 0, 0, 0)
        .unwrap_or(0);
    // Drain the three create-lifecycle messages, then show -> WM_PAINT.
    let nc2 = get_message(0, 0, 0);
    let ncs2 = get_message(0, 0, 0);
    let c2 = get_message(0, 0, 0);
    let was = show_window(hwnd2, true);
    let g8e = was == Ok(false);
    let p2m = get_message(0, 0, 0);
    let g8f = matches!(nc2, Ok(m) if m.message == WM_NCCREATE && m.hwnd == hwnd2)
        && matches!(ncs2, Ok(m) if m.message == WM_NCCALCSIZE && m.hwnd == hwnd2)
        && matches!(c2, Ok(m) if m.message == WM_CREATE && m.hwnd == hwnd2)
        && matches!(p2m, Ok(m) if m.message == WM_PAINT && m.hwnd == hwnd2);
    let g8g = destroy_window(hwnd2).is_ok()
        && matches!(get_message(0, 0, 0), Ok(m) if m.message == WM_DESTROY);
    let g8ok = g8a && g8b && g8c && g8d && hwnd2 != 0 && g8e && g8f && g8g;
    println!(
        "[win32k-test] gate8 empty queue timeout ({:?}), unregistered class, ShowWindow WM_PAINT: {}",
        elapsed,
        if g8ok { "PASS" } else { "FAIL" }
    );
    if !g8ok {
        failures += 1;
    }


    // Gate 9 — SetWindowPos updates geometry and honors no-move/no-size.
    let hwnd3 = create_window_ex(0, "TestWnd", "Positioned", 0, 0, 0, 100, 100, 0, 0, 0)
        .unwrap_or(0);
    let moved = set_window_pos(hwnd3, 40, 50, 320, 240, SWP_NOZORDER).is_ok();
    let positioned = window_state(hwnd3);
    let preserved = set_window_pos(
        hwnd3,
        900,
        900,
        10,
        10,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
    ).is_ok();
    let after_preserve = window_state(hwnd3);
    let nc3 = get_message(0, 0, 0);
    let ncs3 = get_message(0, 0, 0);
    let create3 = get_message(0, 0, 0);
    let move3 = get_message(0, 0, 0);
    let size3 = get_message(0, 0, 0);
    let destroyed3 = destroy_window(hwnd3).is_ok();
    let destroy_msg3 = get_message(0, 0, 0);
    let g9ok = hwnd3 != 0
        && moved
        && matches!(positioned, Some(ref s) if s.x == 40 && s.y == 50 && s.width == 320 && s.height == 240)
        && preserved
        && matches!(after_preserve, Some(ref s) if s.x == 40 && s.y == 50 && s.width == 320 && s.height == 240)
        && matches!(nc3, Ok(m) if m.hwnd == hwnd3 && m.message == WM_NCCREATE)
        && matches!(ncs3, Ok(m) if m.hwnd == hwnd3 && m.message == WM_NCCALCSIZE)
        && matches!(create3, Ok(m) if m.hwnd == hwnd3 && m.message == WM_CREATE)
        && matches!(move3, Ok(m) if m.hwnd == hwnd3 && m.message == WM_MOVE)
        && matches!(size3, Ok(m) if m.hwnd == hwnd3 && m.message == WM_SIZE)
        && destroyed3
        && matches!(destroy_msg3, Ok(m) if m.hwnd == hwnd3 && m.message == WM_DESTROY);
    println!(
        "[win32k-test] gate9 SetWindowPos geometry + SWP_NOMOVE/SWP_NOSIZE: {}",
        if g9ok { "PASS" } else { "FAIL" }
    );
    if !g9ok {
        failures += 1;
    }

    // Cleanup: the class stays registered (harmless in a fresh process).
    let _ = unregister_class("TestWnd");

    if failures == 0 {
        println!("[win32k-test] RESULT: PASS");
    } else {
        println!("[win32k-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
