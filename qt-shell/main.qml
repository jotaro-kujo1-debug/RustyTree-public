// qt-shell — RustyTree's bespoke Qt Wayland compositor (step 3).
// QML + C++. Nested on KWin for testing: this compositor's own window
// is a Wayland client of KWin, and RustyTree windows (wayland.rs)
// connect to THIS compositor's socket (rustytree-0) instead of KWin's.
// The surface protocol is identical, so the hookup transfers unchanged.
// Follows Qt 6.12's minimal-qml example pattern.

import QtQuick
import QtQuick.Window
import QtWayland.Compositor
import QtWayland.Compositor.XdgShell

WaylandCompositor {
    id: compositor
    socketName: "rustytree-0"

    WaylandOutput {
        sizeFollowsWindow: true

        window: Window {
            width: 640
            height: 480
            visible: true
            flags: Qt.FramelessWindowHint
            title: "RustyTree"
            color: "black"

            Repeater {
                model: shellSurfaces
                ShellSurfaceItem {
                    shellSurface: modelData
                    onSurfaceDestroyed: shellSurfaces.remove(index)
                }
            }
        }
    }

    XdgShell {
        onToplevelCreated: (toplevel, xdgSurface) => shellSurfaces.append({shellSurface: xdgSurface})
    }

    ListModel { id: shellSurfaces }
}
