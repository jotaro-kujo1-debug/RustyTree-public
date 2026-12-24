// RustyTree Start widget: Start button paged into Plasma.
// Thin: click pages seat state, emits routing record via
// executable DataSource to seat click sink. Membrane,
// established=false, no PC proof.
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
    property var seatState: ({windows: [], tray: [], apps: [], guestAwake: false})
    // Right-click choose-side menu truth: app id +
    // Seat.menuContext entries (Open here / Open in
    // guest); empty id = menu closed. Widget-local
    // paint only, sink recomputes side from catalog.
    property string menuFor: ""
    property var menuEntries: []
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

    compactRepresentation: Rectangle {
        implicitWidth: 110; implicitHeight: 40
        radius: 4
        // Pressed while menu expanded: same oliveDark
        // pressed paint as task buttons (Seat.startButton).
        color: Seat.startButton(root.seatState, root.expanded).pressed
            ? root.oliveDark : root.startGreen
        border.color: root.oliveDark
        PlasmaComponents.Label {
            anchors.centerIn: parent
            text: "start"; color: "white"
            font.bold: true; font.italic: true; font.pixelSize: 18
        }
        MouseArea {
            anchors.fill: parent
            onClicked: {
                root.expanded = !root.expanded;
                root.menuFor = "";
                root.emitClick(Seat.startRoute(root.seatState));
            }
        }
    }
    // Start menu: svc88 catalog entries (Seat.menuEntries),
    // same icon-ref + pressed truth as the task buttons.
    // Left click emits sink 'launch <id>' (svc89 decides
    // side); right-click paints the plain Open here /
    // Open in guest menu (Seat.menuContext truth, no
    // silent flip), choice emits explicit side=.
    fullRepresentation: Rectangle {
        implicitWidth: 380; implicitHeight: 520
        color: root.oliveLight
        ColumnLayout {
            anchors.fill: parent; anchors.margins: 6; spacing: 2
            PlasmaComponents.Label {
                color: root.inkText; font.bold: true
                text: root.seatState.guestAwake
                    ? "Windows awake" : "Power on Windows"
            }
            Repeater {
                model: Seat.menuEntries(root.seatState)
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 40; radius: 3
                    color: modelData.pressed
                        ? root.oliveDark : root.oliveBar
                    border.color: root.oliveDark
                    Kirigami.Icon {
                        anchors.left: parent.left
                        anchors.leftMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        width: 24; height: 24
                        source: modelData.icon
                            && modelData.icon !== "-"
                            ? modelData.icon : "window"
                    }
                    PlasmaComponents.Label {
                        anchors.fill: parent; anchors.margins: 6
                        anchors.leftMargin: 36
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.label
                            + (modelData.running ? " •" : "")
                        color: modelData.pressed
                            ? "white" : root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.LeftButton
                            | Qt.RightButton
                        onClicked: function(mouse) {
                            if (mouse.button
                                    === Qt.RightButton) {
                                var m = Seat.menuContext(
                                    root.seatState,
                                    modelData.id);
                                root.menuEntries =
                                    typeof m === "string"
                                        ? [] : m;
                                root.menuFor =
                                    typeof m === "string"
                                        ? "" : modelData.id;
                                if (typeof m === "string")
                                    root.emitClick(m);
                            } else {
                                root.menuFor = "";
                                root.emitClick(
                                    Seat.menuClickRoute(
                                        root.seatState,
                                        modelData.id, null));
                                root.expanded = false;
                            }
                        }
                    }
                }
            }
            Item { Layout.fillHeight: true }
        }
        // Choose-side popup: Open here / Open in guest,
        // disabled entries greyed from catalog + guest-
        // awake truth, click emits explicit side= route
        // to the sink and closes menu + Start.
        Rectangle {
            visible: root.menuFor !== ""
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 6
            anchors.left: parent.left
            anchors.leftMargin: 6
            implicitWidth: 200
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
                                    Seat.menuContextRoute(
                                        root.seatState,
                                        root.menuFor,
                                        modelData.action));
                                root.menuFor = "";
                                root.expanded = false;
                            }
                        }
                    }
                }
            }
        }
    }
}
