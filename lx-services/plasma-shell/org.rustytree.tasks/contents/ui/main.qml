// RustyTree task list widget: replaces KDE task manager.
// Merged Linux + guest buttons paged from seat state; click
// routes linux:* kwin-raise, hwnd:* guest-focus, focused
// button toggles to task minimize (classic taskbar); right-click
// paints the classic Restore/Minimize/Maximize/Close menu
// (Seat.taskMenu truth) and emits Seat.taskMenuRoute;
// middle-click / Shift+left-click opens a new instance
// on the owning side (Seat.taskNewInstanceRoute,
// Seat.taskClickKind classification task + pinned
// alike; Shift+right-click is the classic window
// menu, never a new instance); flashing
// guest attention truth paints the classic blinking
// orange button while not pressed (2026-12-24);
// hover ToolTip paints the seat tooltip truth (real
// full title, "-" = none, never label/exe fallback).
// Drag-reorder (2026-12-24): left-drag a task
// button past threshold, drop emits
// Seat.taskReorderRoute (full painted order) to
// the sink, which persists task-order seat truth
// back into shell-state; paint never flips
// locally, next state read paints the new order.
// Plain click (no drag) keeps toggle/focus exact.
// Empty-area right-click (2026-12-24) opens the
// classic taskbar menu (Seat.taskbarMenu truth:
// Show the desktop / Taskbar settings, backed
// entries only) and emits Seat.taskbarContext /
// Seat.taskbarMenuRoute sink records exact.
// Pinned / quick-launch row (2026-12-24) paints
// before task buttons from Seat.pinnedButtons
// (guest pin truth joined to svc88 catalog,
// markers required, host invents nothing); click /
// middle-click / Shift+left-click emits
// Seat.pinnedClickRoute launch record (a pinned
// launch is a new instance) for svc89/kind-11,
// right-click (Shift or not) menu Unpin emits
// Seat.unpinRoute (guest kind 15 re-originates
// pin-remove, paint never flips locally).
// Jump List (2026-12-24): right-click on a task or
// pinned button paints Seat.jumpList guest profile
// truth (Pinned/Recent/Tasks destinations) above
// the classic window menu / Unpin; a jump entry
// click emits Seat.jumpRoute key-only record, sink
// queues svc86 jump| kind 16, guest executes its
// own originated target -- host never names a path.
// Taskbar settings opens this applet's own Plasma
// configure dialog (contents/config + ui/
// configGeneral.qml: showLabels, buttonWidth host
// paint truth read below) via the internal
// configure action; sink record still emitted exact.
// Membrane, established=false, no PC proof.
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
import org.kde.kirigami as Kirigami
import "../code/seat.js" as Seat

PlasmoidItem {
    id: root
    readonly property color oliveBar: "#7a8b4f"
    readonly property color oliveDark: "#4c5a2e"
    readonly property color oliveLight: "#a8b97f"
    readonly property color startGreen: "#5e7c3a"
    readonly property color inkText: "#101408"
    readonly property color flashOrange: "#e07b24"
    property string statePath: "~/.local/share/rustytree/shell-state.txt"
    property string clickSink: "rustytree-shell-click"
    property var seatState: ({windows: [], tray: [], guestAwake: false})
    // Right-click menu truth: window id + Seat.taskMenu
    // entries; empty id = menu closed. Widget-local paint
    // only, seat state re-read on every route emit.
    property string menuFor: ""
    property var menuEntries: []
    // Empty-area taskbar menu truth: widget-local
    // paint only, seat state re-read on route emit.
    property bool barMenuOpen: false
    property var barMenuEntries: []
    // Pinned right-click menu truth: app id or "".
    property string pinMenuFor: ""
    property var pinMenuEntries: []
    // Jump List app binding for the open task menu
    // (window group); entries ride menuEntries.
    property string menuApp: ""
    // Host taskbar settings (configGeneral.qml):
    // defaults match pre-config paint exact (labels
    // on, 160 wide); out-of-range width falls back
    // to 160, never a broken bar.
    readonly property bool showLabels:
        Plasmoid.configuration.showLabels === undefined
            ? true : Plasmoid.configuration.showLabels
    readonly property int buttonWidth: {
        var w = Plasmoid.configuration.buttonWidth;
        return (w >= 48 && w <= 320) ? w : 160;
    }
    function openTaskbarSettings() {
        var act = Plasmoid.internalAction("configure");
        if (act) act.trigger();
    }
    preferredRepresentation: compactRepresentation
    function emitClick(record) {
        exec.run(root.clickSink + " '" + record + "' 2>/dev/null || " +
            "{ mkdir -p ~/.local/share/rustytree; " +
            "printf '%s\\n' '" + record + "' >> " +
            "~/.local/share/rustytree/clicks.log; }");
    }

    Plasma5Support.DataSource {
        id: exec
        engine: "executable"
        connectedSources: []
        onNewData: function(source, data) {
            if (source.indexOf("cat ") === 0)
                root.seatState = Seat.parseState(data["stdout"] || "");
            disconnectSource(source);
        }
        function run(cmd) { connectSource(cmd); }
    }
    Timer {
        interval: 1000; running: true; repeat: true; triggeredOnStart: true
        onTriggered: exec.run("cat " + root.statePath)
    }

    compactRepresentation: RowLayout {
        spacing: 2
        Repeater {
            model: Seat.pinnedButtons(root.seatState)
            delegate: Rectangle {
                required property var modelData
                implicitWidth: 42
                implicitHeight: 36; radius: 3
                color: modelData.pressed
                    ? root.oliveDark : root.oliveBar
                border.color: root.oliveDark
                Kirigami.Icon {
                    anchors.centerIn: parent
                    width: 24; height: 24
                    source: modelData.icon
                        && modelData.icon !== "-"
                        ? modelData.icon : "window"
                }
                ToolTip.text: modelData.label
                ToolTip.visible: pinHover.containsMouse
                ToolTip.delay: 400
                MouseArea {
                    id: pinHover
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton
                        | Qt.RightButton | Qt.MiddleButton
                    onClicked: function(mouse) {
                        root.barMenuOpen = false;
                        root.menuFor = "";
                        var kind = Seat.taskClickKind(
                            mouse.button === Qt.MiddleButton
                                ? "middle"
                                : mouse.button
                                    === Qt.RightButton
                                    ? "right" : "left",
                            !!(mouse.modifiers
                                & Qt.ShiftModifier));
                        if (kind === "menu") {
                            root.pinMenuEntries =
                                Seat.jumpList(
                                    root.seatState,
                                    modelData.id).concat(
                                [{action: "unpin",
                                  label:
                                    "Unpin from taskbar",
                                  enabled: true}]);
                            root.pinMenuFor =
                                root.pinMenuFor
                                    === modelData.id
                                ? "" : modelData.id;
                        } else {
                            root.pinMenuFor = "";
                            root.emitClick(
                                Seat.pinnedClickRoute(
                                    root.seatState,
                                    modelData.id, null));
                        }
                    }
                }
            }
        }
        Repeater {
            model: Seat.taskButtons(root.seatState)
            delegate: Rectangle {
                required property var modelData
                required property int index
                // Drag-reorder paint state, widget-local
                // only; order truth is seat task-order.
                property real dragDx: 0
                property bool suppressClick: false
                z: dragDx !== 0 ? 1 : 0
                transform: Translate { x: dragDx }
                // Attention blink phase, widget-local paint
                // only; flashing truth is seat/guest-owned.
                property bool flashOn: false
                Timer {
                    interval: 500; repeat: true
                    running: modelData.flashing
                        && !modelData.pressed
                    onTriggered: parent.flashOn =
                        !parent.flashOn
                    onRunningChanged: if (!running)
                        parent.flashOn = false
                }
                implicitWidth: root.showLabels
                    ? root.buttonWidth : 42
                implicitHeight: 36; radius: 3
                color: modelData.pressed ? root.oliveDark
                    : (modelData.flashing && flashOn
                        ? root.flashOrange : root.oliveBar)
                border.color: root.oliveDark
                Kirigami.Icon {
                    anchors.left: parent.left
                    anchors.leftMargin: root.showLabels ? 6 : 9
                    anchors.verticalCenter: parent.verticalCenter
                    width: 24; height: 24
                    source: modelData.icon && modelData.icon !== "-"
                        ? modelData.icon : "window"
                }
                PlasmaComponents.Label {
                    visible: root.showLabels
                    anchors.fill: parent; anchors.margins: 6
                    anchors.leftMargin: 36
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    text: modelData.title
                    color: modelData.pressed ? "white" : root.inkText
                }
                // Hover tooltip: real full-title text
                // from the seat model (markers/stale
                // never paint here, "-" = none known,
                // no ToolTip shown).
                ToolTip.text: modelData.tooltip || ""
                ToolTip.visible: hoverArea.containsMouse
                    && modelData.tooltip
                    && modelData.tooltip !== "-"
                ToolTip.delay: 400
                MouseArea {
                    id: hoverArea
                    property real dragStartX: 0
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton
                        | Qt.RightButton | Qt.MiddleButton
                    onPressed: function(mouse) {
                        if (mouse.button === Qt.LeftButton) {
                            dragStartX = mouse.x;
                            parent.dragDx = 0;
                        }
                    }
                    onPositionChanged: function(mouse) {
                        if ((mouse.buttons & Qt.LeftButton)
                                && Math.abs(mouse.x
                                    - dragStartX) > 8)
                            parent.dragDx =
                                mouse.x - dragStartX;
                    }
                    onReleased: function(mouse) {
                        if (mouse.button !== Qt.LeftButton
                                || parent.dragDx === 0)
                            return;
                        var step = parent.width + 2;
                        var count = Seat.taskButtons(
                            root.seatState).length;
                        var target = index + Math.round(
                            parent.dragDx / step);
                        target = Math.max(0, Math.min(
                            count - 1, target));
                        parent.dragDx = 0;
                        if (target !== index) {
                            parent.suppressClick = true;
                            root.menuFor = "";
                            root.emitClick(
                                Seat.taskReorderRoute(
                                    root.seatState,
                                    modelData.id, target));
                        }
                    }
                    onClicked: function(mouse) {
                        if (parent.suppressClick) {
                            parent.suppressClick = false;
                            return;
                        }
                        root.barMenuOpen = false;
                        var kind = Seat.taskClickKind(
                            mouse.button === Qt.MiddleButton
                                ? "middle"
                                : mouse.button
                                    === Qt.RightButton
                                    ? "right" : "left",
                            !!(mouse.modifiers
                                & Qt.ShiftModifier));
                        if (kind === "new-instance") {
                            root.menuFor = "";
                            root.emitClick(
                                Seat.taskNewInstanceRoute(
                                    root.seatState,
                                    modelData.id));
                        } else if (kind === "menu") {
                            var m = Seat.taskMenu(
                                root.seatState, modelData.id);
                            root.menuApp =
                                modelData.group || "";
                            root.menuEntries =
                                typeof m === "string" ? []
                                : Seat.jumpList(
                                    root.seatState,
                                    root.menuApp).concat(m);
                            root.menuFor =
                                typeof m === "string"
                                    ? "" : modelData.id;
                            if (typeof m === "string")
                                root.emitClick(m);
                        } else {
                            root.menuFor = "";
                            root.emitClick(Seat.clickRoute(
                                root.seatState, modelData.id));
                        }
                    }
                }
            }
        }
        // Empty taskbar area: fills the bar past the
        // buttons; right-click toggles the classic
        // taskbar menu, left-click closes menus.
        Item {
            Layout.fillWidth: true
            Layout.minimumWidth: 40
            implicitHeight: 36
            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.LeftButton
                    | Qt.RightButton
                onClicked: function(mouse) {
                    root.menuFor = "";
                    if (mouse.button
                            === Qt.RightButton) {
                        root.barMenuOpen =
                            !root.barMenuOpen;
                        root.barMenuEntries =
                            Seat.taskbarMenu(
                                root.seatState);
                        root.emitClick(
                            Seat.taskbarContext(
                                root.seatState,
                                root.barMenuOpen));
                    } else {
                        root.barMenuOpen = false;
                    }
                }
            }
        }
    }

    // Classic taskbar empty-area menu popup: Show
    // the desktop / Taskbar settings (Seat.taskbarMenu
    // truth, disabled greyed), click emits the route
    // record to the sink exact.
    Rectangle {
        visible: root.barMenuOpen
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.left: parent.left
        implicitWidth: 200
        implicitHeight: root.barMenuEntries.length * 32 + 4
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 2
            spacing: 0
            Repeater {
                model: root.barMenuEntries
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: root.oliveLight
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        verticalAlignment: Text.AlignVCenter
                        text: modelData.label
                        color: modelData.enabled
                            ? root.inkText : root.oliveBar
                    }
                    MouseArea {
                        anchors.fill: parent
                        enabled: modelData.enabled
                        onClicked: {
                            root.emitClick(
                                Seat.taskbarMenuRoute(
                                    root.seatState,
                                    modelData.action));
                            root.barMenuOpen = false;
                            if (modelData.action
                                    === "taskbar-settings")
                                root.openTaskbarSettings();
                        }
                    }
                }
            }
        }
    }

    // Pinned right-click menu popup: Jump List
    // entries (Seat.jumpList truth) above Unpin
    // from taskbar (guest kind 15 re-originates
    // pin-remove); jump click emits Seat.jumpRoute.
    Rectangle {
        visible: root.pinMenuFor !== ""
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.left: parent.left
        implicitWidth: 220
        implicitHeight: root.pinMenuEntries.length * 32 + 4
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 2
            spacing: 0
            Repeater {
                model: root.pinMenuEntries
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: root.oliveLight
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.label
                        color: modelData.enabled
                            ? root.inkText : root.oliveBar
                    }
                    MouseArea {
                        anchors.fill: parent
                        enabled: modelData.enabled
                        onClicked: {
                            root.emitClick(
                                modelData.action === "jump"
                                ? Seat.jumpRoute(
                                    root.seatState,
                                    root.pinMenuFor,
                                    modelData.section,
                                    modelData.order)
                                : Seat.unpinRoute(
                                    root.seatState,
                                    root.pinMenuFor));
                            root.pinMenuFor = "";
                        }
                    }
                }
            }
        }
    }

    // Classic task menu popup: Restore/Minimize/Maximize/
    // Pin-or-Unpin/Close,
    // disabled entries greyed from seat truth (min/max
    // / modal), click emits the route record to the sink.
    Rectangle {
        visible: root.menuFor !== ""
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.left: parent.left
        implicitWidth: 220
        implicitHeight: root.menuEntries.length * 32 + 4
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 2
            spacing: 0
            Repeater {
                model: root.menuEntries
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: root.oliveLight
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        verticalAlignment: Text.AlignVCenter
                        text: modelData.label
                        color: modelData.enabled
                            ? root.inkText : root.oliveBar
                    }
                    MouseArea {
                        anchors.fill: parent
                        enabled: modelData.enabled
                        onClicked: {
                            root.emitClick(
                                modelData.action === "jump"
                                ? Seat.jumpRoute(
                                    root.seatState,
                                    root.menuApp,
                                    modelData.section,
                                    modelData.order)
                                : Seat.taskMenuRoute(
                                    root.seatState,
                                    root.menuFor,
                                    modelData.action));
                            root.menuFor = "";
                        }
                    }
                }
            }
        }
    }
}
