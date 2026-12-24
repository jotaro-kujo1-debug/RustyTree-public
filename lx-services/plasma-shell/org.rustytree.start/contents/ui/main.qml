// RustyTree Start widget: Start button paged into Plasma.
// Thin: click pages seat state, emits routing record via
// executable DataSource to seat click sink. Membrane,
// established=false, no PC proof.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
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
        radius: 4; color: root.startGreen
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
                root.emitClick(Seat.startRoute(root.seatState));
            }
        }
    }
    fullRepresentation: Rectangle {
        implicitWidth: 380; implicitHeight: 520
        color: root.oliveLight
        PlasmaComponents.Label {
            anchors.centerIn: parent; color: root.inkText
            text: root.seatState.guestAwake
                ? "Windows awake" : "Power on Windows"
        }
    }
}
