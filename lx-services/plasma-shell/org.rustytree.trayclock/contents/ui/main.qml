// RustyTree tray/clock widget: guest tray paged from seat
// state beside host clock; ^ overflow popup paints the
// hidden icons the main row excludes. Clock click
// (2026-12-24) toggles the host Olive calendar popup
// (Seat.calendarModel grid, prev/next month nav) and
// emits Seat.clockClick to the sink; toast stack (2026-12-24) paints seat
// toast truth above the tray, click raises the
// owner and dismisses, X dismisses only; hover shows the
// full host date. Clock right-click (2026-12-24)
// opens the classic taskbar context menu
// (Seat.clockMenu: Adjust date/time / Taskbar
// settings), emits Seat.clockContext on toggle and
// Seat.clockMenuRoute on entry. Host clock/taskbar
// truth only, no guest intent. Membrane,
// established=false.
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
    property string statePath: "~/.local/share/rustytree/shell-state.txt"
    property string clickSink: "rustytree-shell-click"
    property var seatState: ({windows: [], tray: [], toasts: [], guestAwake: false})
    property string clockText: ""
    property string dateText: ""
    // Overflow popup open truth: widget-local paint only
    // (tasks menuFor shape), never seat-claimed; host-local
    // popup holds no guest grab, so closing it emits no
    // svc86 dismiss -- that verb is guest popup truth.
    property bool overflowOpen: false
    // Calendar popup truth: same widget-local shape;
    // open state rides the clock-click sink record,
    // month nav is paint only (no sink record, host
    // date math in Seat.calendarModel).
    property bool calendarOpen: false
    // Clock right-click menu truth: widget-local paint
    // only (tasks menuFor shape), entries from
    // Seat.clockMenu, open state rides the
    // clock-context sink record.
    property bool clockMenuOpen: false
    property var clockMenuEntries: []
    property int todayYear: 0
    property int todayMonth: 0
    property int todayDay: 0
    property int viewYear: 0
    property int viewMonth: 0
    property var calModel: Seat.calendarModel(
        root.viewYear, root.viewMonth, root.todayYear,
        root.todayMonth, root.todayDay)
    function shiftMonth(delta) {
        var m = root.viewMonth + delta;
        var y = root.viewYear;
        if (m < 1) { m = 12; y -= 1; }
        if (m > 12) { m = 1; y += 1; }
        root.viewYear = y;
        root.viewMonth = m;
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
        onTriggered: {
            exec.run("cat " + root.statePath);
            var now = new Date();
            root.clockText = Qt.formatTime(now, "h:mm AP");
            root.dateText = Qt.formatDate(now,
                "dddd, MMMM d, yyyy");
            root.todayYear = now.getFullYear();
            root.todayMonth = now.getMonth() + 1;
            root.todayDay = now.getDate();
            if (root.viewYear === 0) {
                root.viewYear = root.todayYear;
                root.viewMonth = root.todayMonth;
            }
        }
    }

    compactRepresentation: RowLayout {
        spacing: 4
        // Overflow ^: paints only while hidden icons exist
        // (Seat.trayOverflow), toggles the popup below.
        PlasmaComponents.ToolButton {
            visible: Seat.trayOverflow(root.seatState).length > 0
            text: "^"
            onClicked: {
                root.calendarOpen = false;
                root.clockMenuOpen = false;
                root.overflowOpen = !root.overflowOpen;
            }
        }
        // Paint Seat.trayButtons: seat tray order, session
        // markers + hidden excluded; click emits
        // Seat.trayClick so a removed icon refuses stale
        // instead of routing, and closes the overflow.
        Repeater {
            model: Seat.trayButtons(root.seatState)
            delegate: PlasmaComponents.ToolButton {
                required property var modelData
                // Real guest tray pixels paint ahead of
                // catalog icon-ref (2026-12-24 px: PNG
                // data URI from seat.js trayPxDataUri;
                // "-" = no pixels, catalog icon-ref
                // fallback, "-" icon = window).
                icon.source: modelData.icon_px
                    && modelData.icon_px !== "-"
                    ? modelData.icon_px : ""
                icon.name: modelData.icon_px
                    && modelData.icon_px !== "-"
                    ? ""
                    : modelData.icon
                        && modelData.icon !== "-"
                        ? modelData.icon : "window"
                text: modelData.title
                // Hover tooltip: real guest szTip text
                // from the seat model (markers/stale
                // never paint here, "-" = none known,
                // no ToolTip shown, label never faked
                // as hover truth).
                ToolTip.text: modelData.tooltip || ""
                ToolTip.visible: hovered
                    && modelData.tooltip
                    && modelData.tooltip !== "-"
                ToolTip.delay: 400
                onClicked: {
                    root.overflowOpen = false;
                    root.emitClick(Seat.trayClick(
                        root.seatState, modelData.id));
                }
                // Double-click: classic tray default
                // action, forward tray-dblclick (kind 9
                // WM_LBUTTONDBLCLK guest-side); the
                // first click already queued kind 7,
                // same sequence the guest shell sends.
                onDoubleClicked: {
                    root.overflowOpen = false;
                    root.emitClick(Seat.trayDblclick(
                        root.seatState, modelData.id));
                }
                // Right-click: guest app owns its tray
                // menu; forward tray-context (kind 8).
                // Middle-click: forward tray-middleclick
                // (kind 10 WM_MBUTTONUP guest-side).
                // Left click stays ToolButton's.
                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.RightButton
                        | Qt.MiddleButton
                    onClicked: function(mouse) {
                        root.overflowOpen = false;
                        root.emitClick(
                            mouse.button === Qt.MiddleButton
                            ? Seat.trayMiddleclick(
                                root.seatState, modelData.id)
                            : Seat.trayContext(
                                root.seatState, modelData.id));
                    }
                }
            }
        }
        // Clock button: classic tray clock click opens
        // the calendar flyout below; right-click opens
        // the classic taskbar context menu below
        // (Adjust date/time / Taskbar settings, host
        // routes); pressed paint (oliveDark/white)
        // while either is open, hover tooltip is the
        // full host date, left click emits
        // Seat.clockClick (host-calendar) and right
        // click Seat.clockContext (host-taskbar-menu)
        // to the sink, no guest intent, both close
        // the overflow and each other.
        Rectangle {
            implicitWidth: clockLabel.implicitWidth + 16
            implicitHeight: 28
            radius: 3
            color: root.calendarOpen || root.clockMenuOpen
                ? root.oliveDark : "transparent"
            border.color: root.calendarOpen
                    || root.clockMenuOpen
                ? root.oliveDark : "transparent"
            PlasmaComponents.Label {
                id: clockLabel
                anchors.centerIn: parent
                text: root.clockText
                color: root.calendarOpen
                        || root.clockMenuOpen
                    ? "white" : root.inkText
            }
            ToolTip.text: root.dateText
            ToolTip.visible: clockMouse.containsMouse
                && root.dateText !== ""
            ToolTip.delay: 400
            MouseArea {
                id: clockMouse
                anchors.fill: parent
                hoverEnabled: true
                acceptedButtons: Qt.LeftButton
                    | Qt.RightButton
                onClicked: function(mouse) {
                    root.overflowOpen = false;
                    if (mouse.button
                            === Qt.RightButton) {
                        root.calendarOpen = false;
                        root.clockMenuEntries
                            = Seat.clockMenu(
                                root.seatState);
                        root.clockMenuOpen
                            = !root.clockMenuOpen;
                        root.emitClick(
                            Seat.clockContext(
                                root.seatState,
                                root.clockMenuOpen));
                        return;
                    }
                    root.clockMenuOpen = false;
                    root.calendarOpen
                        = !root.calendarOpen;
                    if (root.calendarOpen) {
                        root.viewYear = root.todayYear;
                        root.viewMonth
                            = root.todayMonth;
                    }
                    root.emitClick(Seat.clockClick(
                        root.seatState,
                        root.calendarOpen));
                }
            }
        }
    }

    // Toast stack: seat toast truth (Seat.toastButtons)
    // above the tray, newest last in seat order;
    // click emits Seat.toastClick (raise owner,
    // sink recomputes + persists removal), X emits
    // Seat.toastDismiss (dismiss, no raise). Paint
    // drops a toast whose owner closed under it.
    Rectangle {
        visible: Seat.toastButtons(root.seatState).length > 0
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.right: parent.right
        implicitWidth: 260
        implicitHeight: Seat.toastButtons(root.seatState).length * 44 + 4
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 2
            spacing: 0
            Repeater {
                model: Seat.toastButtons(root.seatState)
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 44
                    color: root.oliveLight
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 28
                        verticalAlignment: Text.AlignVCenter
                        wrapMode: Text.WordWrap
                        elide: Text.ElideRight
                        text: modelData.title
                        color: root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
                        anchors.rightMargin: 28
                        onClicked: root.emitClick(
                            Seat.toastClick(
                                root.seatState, modelData.id))
                    }
                    PlasmaComponents.ToolButton {
                        anchors.right: parent.right
                        anchors.top: parent.top
                        text: "x"
                        onClicked: root.emitClick(
                            Seat.toastDismiss(
                                root.seatState, modelData.id))
                    }
                }
            }
        }
    }

    // Overflow popup: hidden icons (Seat.trayOverflow) in
    // seat order; click emits Seat.trayOverflowClick
    // (existing tray-click sink record, guest kind 7) and
    // closes. Visible binding also drops the popup when
    // the last hidden icon unhides/removes under it.
    Rectangle {
        visible: root.overflowOpen
            && Seat.trayOverflow(root.seatState).length > 0
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.left: parent.left
        implicitWidth: 200
        implicitHeight: Seat.trayOverflow(root.seatState).length * 32 + 4
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 2
            spacing: 0
            Repeater {
                model: Seat.trayOverflow(root.seatState)
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: root.oliveLight
                    Kirigami.Icon {
                        anchors.left: parent.left
                        anchors.leftMargin: 6
                        anchors.verticalCenter:
                            parent.verticalCenter
                        width: 20; height: 20
                        // Guest px pixels ahead of
                        // catalog icon-ref (main row
                        // shape); "-" = fallback.
                        source: modelData.icon_px
                            && modelData.icon_px !== "-"
                            ? modelData.icon_px
                            : modelData.icon
                                && modelData.icon !== "-"
                                ? modelData.icon
                                : "window"
                    }
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 32
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.title
                        color: root.inkText
                    }
                    // Hover tooltip same truth as the
                    // main row: szTip text only, "-"
                    // shows nothing.
                    ToolTip.text: modelData.tooltip || ""
                    ToolTip.visible: trayMouse.containsMouse
                        && modelData.tooltip
                        && modelData.tooltip !== "-"
                    ToolTip.delay: 400
                    MouseArea {
                        id: trayMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.LeftButton
                            | Qt.RightButton
                            | Qt.MiddleButton
                        onDoubleClicked: function(mouse) {
                            if (mouse.button
                                    !== Qt.LeftButton)
                                return;
                            root.emitClick(
                                Seat.trayOverflowDblclick(
                                    root.seatState,
                                    modelData.id));
                            root.overflowOpen = false;
                        }
                        onClicked: function(mouse) {
                            root.emitClick(
                                mouse.button === Qt.RightButton
                                ? Seat.trayOverflowContext(
                                    root.seatState, modelData.id)
                                : mouse.button
                                    === Qt.MiddleButton
                                ? Seat.trayOverflowMiddleclick(
                                    root.seatState, modelData.id)
                                : Seat.trayOverflowClick(
                                    root.seatState, modelData.id));
                            root.overflowOpen = false;
                        }
                    }
                }
            }
        }
    }

    // Calendar popup: Seat.calendarModel 6x7 grid for
    // viewYear/viewMonth (host date truth), today
    // oliveDark/white, adjacent-month days dimmed,
    // prev/next nav paint-only. Visible only while
    // open with a valid model (bad date = refused
    // string model, popup stays shut, never a fake
    // grid). Toggle clock click closes it.
    Rectangle {
        visible: root.calendarOpen
            && root.calModel.cells !== undefined
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.right: parent.right
        implicitWidth: 224
        implicitHeight: 32 + 20 + 6 * 26 + 8
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 4
            spacing: 0
            RowLayout {
                Layout.fillWidth: true
                spacing: 0
                PlasmaComponents.ToolButton {
                    text: "<"
                    onClicked: root.shiftMonth(-1)
                }
                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: root.calModel.month_name
                        !== undefined
                        ? root.calModel.month_name
                            + " " + root.viewYear : ""
                    color: root.inkText
                }
                PlasmaComponents.ToolButton {
                    text: ">"
                    onClicked: root.shiftMonth(1)
                }
            }
            Row {
                Repeater {
                    model: root.calModel.weekdays
                        !== undefined
                        ? root.calModel.weekdays : []
                    delegate: PlasmaComponents.Label {
                        required property var modelData
                        width: 30; height: 20
                        horizontalAlignment:
                            Text.AlignHCenter
                        text: modelData
                        color: root.oliveDark
                    }
                }
            }
            Grid {
                columns: 7
                Repeater {
                    model: root.calModel.cells
                        !== undefined
                        ? root.calModel.cells : []
                    delegate: Rectangle {
                        required property var modelData
                        width: 30; height: 26
                        radius: 3
                        color: modelData.today
                            ? root.oliveDark
                            : "transparent"
                        PlasmaComponents.Label {
                            anchors.centerIn: parent
                            text: modelData.day
                            color: modelData.today
                                ? "white" : root.inkText
                            opacity: modelData.in_month
                                || modelData.today
                                ? 1.0 : 0.45
                        }
                    }
                }
            }
        }
    }

    // Clock right-click menu popup: Seat.clockMenu
    // entries (Adjust date/time / Taskbar settings),
    // disabled greyed from model truth, entry click
    // emits Seat.clockMenuRoute to the sink (host
    // route, no guest intent) and closes.
    Rectangle {
        visible: root.clockMenuOpen
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 40
        anchors.right: parent.right
        implicitWidth: 200
        implicitHeight: root.clockMenuEntries.length
            * 32 + 4
        color: root.oliveLight
        border.color: root.oliveDark
        radius: 3
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 2
            spacing: 0
            Repeater {
                model: root.clockMenuEntries
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: root.oliveLight
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        verticalAlignment:
                            Text.AlignVCenter
                        text: modelData.label
                        color: modelData.enabled
                            ? root.inkText
                            : root.oliveBar
                    }
                    MouseArea {
                        anchors.fill: parent
                        enabled: modelData.enabled
                        onClicked: {
                            root.emitClick(
                                Seat.clockMenuRoute(
                                    root.seatState,
                                    modelData.action));
                            root.clockMenuOpen = false;
                        }
                    }
                }
            }
        }
    }
}
