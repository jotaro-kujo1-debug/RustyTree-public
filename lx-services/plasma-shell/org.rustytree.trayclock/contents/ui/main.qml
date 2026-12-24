// RustyTree tray/clock widget: guest tray paged from seat
// state beside host clock; ^ overflow popup paints the
// hidden icons the main row excludes. Membrane,
// established=false.
import QtQuick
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
    property var seatState: ({windows: [], tray: [], guestAwake: false})
    property string clockText: ""
    // Overflow popup open truth: widget-local paint only
    // (tasks menuFor shape), never seat-claimed; host-local
    // popup holds no guest grab, so closing it emits no
    // svc86 dismiss -- that verb is guest popup truth.
    property bool overflowOpen: false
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
            root.clockText = Qt.formatTime(new Date(), "h:mm AP");
        }
    }

    compactRepresentation: RowLayout {
        spacing: 4
        // Overflow ^: paints only while hidden icons exist
        // (Seat.trayOverflow), toggles the popup below.
        PlasmaComponents.ToolButton {
            visible: Seat.trayOverflow(root.seatState).length > 0
            text: "^"
            onClicked: root.overflowOpen = !root.overflowOpen
        }
        // Paint Seat.trayButtons: seat tray order, session
        // markers + hidden excluded; click emits
        // Seat.trayClick so a removed icon refuses stale
        // instead of routing, and closes the overflow.
        Repeater {
            model: Seat.trayButtons(root.seatState)
            delegate: PlasmaComponents.ToolButton {
                required property var modelData
                // Icon-ref truth paints beside the title
                // (tasks widget shape); "-" = window.
                icon.name: modelData.icon
                    && modelData.icon !== "-"
                    ? modelData.icon : "window"
                text: modelData.title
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
        PlasmaComponents.Label {
            text: root.clockText; color: root.inkText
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
                        source: modelData.icon
                            && modelData.icon !== "-"
                            ? modelData.icon : "window"
                    }
                    PlasmaComponents.Label {
                        anchors.fill: parent
                        anchors.leftMargin: 32
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.title
                        color: root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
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
}
