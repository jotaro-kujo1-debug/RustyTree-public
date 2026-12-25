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
    // guest / Pin-Unpin to taskbar, pinned truth
    // 2026-12-24 guest pin records + markers)
    // guest); empty id = menu closed. Widget-local
    // paint only, sink recomputes side from catalog.
    property string menuFor: ""
    property var menuEntries: []
    // Start search (2026-12-24): widget-local query
    // filtering the same svc88 catalog entries the
    // menu paints (Seat.menuSearch mirror of
    // plasma_shell.start_search); empty = full menu,
    // bad query paints no entries, Enter launches the
    // top match via Seat.menuSearchRoute (sink/svc89
    // recompute, claim never trusted). Query never
    // crosses the seat. Membrane, established=false.
    property string searchQuery: ""
    // Start search keyboard nav (2026-12-24):
    // widget-local selection over searchEntries,
    // Up/Down wrap via Seat.menuSearchNav (mirror
    // of plasma_shell.start_search_nav), Enter
    // launches the selected match, hover syncs the
    // same index so mouse and keys never disagree.
    // Resets to the top match on query edit, menu
    // open, and Escape. Selection never crosses
    // the seat. Membrane, established=false.
    property int searchIndex: 0
    // All Programs expand/collapse (2026-12-24):
    // widget-local disclosure over the one svc88
    // catalog (Seat.menuAllPrograms mirror of
    // plasma_shell.start_all_programs); collapsed
    // paints no catalog rows under the Pinned/
    // Recent/Frequent sections, expanded paints
    // the full catalog, a search query overrides
    // collapse. Resets collapsed on menu open.
    // Never crosses the seat, like the query.
    // Membrane, established=false.
    property bool allPrograms: false
    property var searchEntries: {
        var m = Seat.menuAllPrograms(root.seatState,
                                     root.allPrograms,
                                     root.searchQuery);
        return typeof m === "string" ? [] : m.entries;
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
                if (!root.expanded) {
                    root.searchQuery = "";
                    root.searchIndex = 0;
                    root.allPrograms = false;
                }
                root.expanded = !root.expanded;
                root.menuFor = "";
                root.emitClick(Seat.startRoute(root.seatState));
            }
        }
    }
    // Start menu: svc88 catalog entries filtered by the
    // search box (Seat.menuSearch; empty query = full
    // Seat.menuEntries list), same icon-ref + pressed
    // truth as the task buttons.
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
            PlasmaComponents.TextField {
                id: searchField
                Layout.fillWidth: true
                placeholderText: "Search programs"
                maximumLength: 64
                text: root.searchQuery
                onTextEdited: {
                    root.searchQuery = text;
                    root.searchIndex = 0;
                }
                onAccepted: {
                    var r = Seat.menuSearchRoute(
                        root.seatState, root.searchQuery,
                        root.searchIndex);
                    root.emitClick(r);
                    if (r.indexOf("refused") !== 0) {
                        root.searchQuery = "";
                        root.searchIndex = 0;
                        root.menuFor = "";
                        root.expanded = false;
                    }
                }
                Keys.onDownPressed: function(event) {
                    var n = Seat.menuSearchNav(
                        root.seatState, root.searchQuery,
                        root.searchIndex, 1);
                    if (typeof n === "number")
                        root.searchIndex = n;
                    event.accepted = true;
                }
                Keys.onUpPressed: function(event) {
                    var n = Seat.menuSearchNav(
                        root.seatState, root.searchQuery,
                        root.searchIndex, -1);
                    if (typeof n === "number")
                        root.searchIndex = n;
                    event.accepted = true;
                }
                Keys.onEscapePressed: {
                    root.searchQuery = "";
                    root.searchIndex = 0;
                }
            }
            // Start Pinned (2026-12-24): guest pin truth
            // in guest pin order both faces paint
            // (Seat.menuPinned mirror of
            // plasma_shell.start_pinned), marker-gated,
            // shown only with no search query; click =
            // existing launch record, sink/svc89
            // recompute. Non-Start pins stay in the
            // taskbar pinned row only.
            PlasmaComponents.Label {
                visible: root.searchQuery.trim() === ""
                    && Seat.menuPinned(root.seatState)
                        .length > 0
                color: root.inkText; font.bold: true
                text: "Pinned"
            }
            Repeater {
                model: root.searchQuery.trim() === ""
                    ? Seat.menuPinned(root.seatState) : []
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32; radius: 3
                    color: modelData.pressed
                        ? root.oliveDark : root.oliveLight
                    border.color: root.oliveDark
                    Kirigami.Icon {
                        anchors.left: parent.left
                        anchors.leftMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        width: 20; height: 20
                        source: modelData.icon
                            && modelData.icon !== "-"
                            ? modelData.icon : "window"
                    }
                    PlasmaComponents.Label {
                        anchors.fill: parent; anchors.margins: 6
                        anchors.leftMargin: 32
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.label
                            + (modelData.route_badge
                               ? " [" + modelData.route_badge
                                 + "]" : "")
                            + (modelData.running ? " \u2022" : "")
                        color: modelData.pressed
                            ? "white" : root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: {
                            root.menuFor = "";
                            root.emitClick(
                                Seat.menuClickRoute(
                                    root.seatState,
                                    modelData.id, null));
                            root.searchQuery = "";
                            root.searchIndex = 0;
                            root.expanded = false;
                        }
                    }
                }
            }
            // Start Recent (2026-12-24): writer-observed
            // appearance history both faces paint
            // (Seat.menuRecent mirror of
            // plasma_shell.start_recent), shown only
            // with no search query; click = existing
            // launch record, sink/svc89 recompute.
            PlasmaComponents.Label {
                visible: root.searchQuery.trim() === ""
                    && Seat.menuRecent(root.seatState)
                        .length > 0
                color: root.inkText; font.bold: true
                text: "Recent"
            }
            Repeater {
                model: root.searchQuery.trim() === ""
                    ? Seat.menuRecent(root.seatState) : []
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32; radius: 3
                    color: modelData.pressed
                        ? root.oliveDark : root.oliveLight
                    border.color: root.oliveDark
                    Kirigami.Icon {
                        anchors.left: parent.left
                        anchors.leftMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        width: 20; height: 20
                        source: modelData.icon
                            && modelData.icon !== "-"
                            ? modelData.icon : "window"
                    }
                    PlasmaComponents.Label {
                        anchors.fill: parent; anchors.margins: 6
                        anchors.leftMargin: 32
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.label
                            + (modelData.route_badge
                               ? " [" + modelData.route_badge
                                 + "]" : "")
                            + (modelData.running ? " \u2022" : "")
                        color: modelData.pressed
                            ? "white" : root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: {
                            root.menuFor = "";
                            root.emitClick(
                                Seat.menuClickRoute(
                                    root.seatState,
                                    modelData.id, null));
                            root.searchQuery = "";
                            root.searchIndex = 0;
                            root.expanded = false;
                        }
                    }
                }
            }
            // Start Frequent (2026-12-24): same observed
            // entries as Recent, uses descending, ties
            // keep recent order (Seat.menuFrequent mirror
            // of plasma_shell.start_frequent), shown only
            // with no search query, same row + launch
            // record as Recent; no second counter, no
            // dedupe invented -- both paints read the
            // one recent seat truth.
            PlasmaComponents.Label {
                visible: root.searchQuery.trim() === ""
                    && Seat.menuFrequent(root.seatState)
                        .length > 0
                color: root.inkText; font.bold: true
                text: "Frequent"
            }
            Repeater {
                model: root.searchQuery.trim() === ""
                    ? Seat.menuFrequent(root.seatState) : []
                delegate: Rectangle {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32; radius: 3
                    color: modelData.pressed
                        ? root.oliveDark : root.oliveLight
                    border.color: root.oliveDark
                    Kirigami.Icon {
                        anchors.left: parent.left
                        anchors.leftMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        width: 20; height: 20
                        source: modelData.icon
                            && modelData.icon !== "-"
                            ? modelData.icon : "window"
                    }
                    PlasmaComponents.Label {
                        anchors.fill: parent; anchors.margins: 6
                        anchors.leftMargin: 32
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: modelData.label
                            + (modelData.route_badge
                               ? " [" + modelData.route_badge
                                 + "]" : "")
                            + (modelData.running ? " \u2022" : "")
                        color: modelData.pressed
                            ? "white" : root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: {
                            root.menuFor = "";
                            root.emitClick(
                                Seat.menuClickRoute(
                                    root.seatState,
                                    modelData.id, null));
                            root.searchQuery = "";
                            root.searchIndex = 0;
                            root.expanded = false;
                        }
                    }
                }
            }
            // All Programs row: paints only with no
            // search query and a non-empty catalog
            // (count from the same menuAllPrograms
            // truth); click toggles the widget-local
            // disclosure, pressed paint while
            // expanded, no seat record emitted --
            // catalog rows below are the existing
            // searchEntries Repeater (menuClickRoute
            // launch / right-click menuContext exact).
            Rectangle {
                visible: root.searchQuery.trim() === ""
                    && Seat.menuAllPrograms(root.seatState,
                            root.allPrograms,
                            root.searchQuery).count > 0
                Layout.fillWidth: true
                implicitHeight: 32; radius: 3
                color: root.allPrograms
                    ? root.oliveDark : root.oliveBar
                border.color: root.oliveDark
                PlasmaComponents.Label {
                    anchors.fill: parent; anchors.margins: 6
                    verticalAlignment: Text.AlignVCenter
                    text: "All Programs"
                        + (root.allPrograms
                            ? " \u25be" : " \u25b8")
                    color: root.allPrograms
                        ? "white" : root.inkText
                    font.bold: true
                }
                MouseArea {
                    anchors.fill: parent
                    onClicked:
                        root.allPrograms = !root.allPrograms
                }
            }
            PlasmaComponents.Label {
                visible: root.searchQuery.trim() !== ""
                    && root.searchEntries.length === 0
                color: root.inkText
                text: "No matches"
            }
            Repeater {
                model: root.searchEntries
                delegate: Rectangle {
                    required property var modelData
                    required property int index
                    // Keyboard selection paint: same
                    // oliveDark/white as pressed, plus
                    // a 2px border so selected and
                    // pressed stay distinguishable;
                    // only while a query is active.
                    readonly property bool selected:
                        root.searchQuery.trim() !== ""
                        && index === root.searchIndex
                    Layout.fillWidth: true
                    implicitHeight: 40; radius: 3
                    color: modelData.pressed || selected
                        ? root.oliveDark : root.oliveBar
                    border.color: root.oliveDark
                    border.width: selected ? 2 : 1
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
                            + (modelData.route_badge
                               ? " [" + modelData.route_badge
                                 + "]" : "")
                            + (modelData.running ? " •" : "")
                        color: modelData.pressed || selected
                            ? "white" : root.inkText
                    }
                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered:
                            root.searchIndex = index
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
                                root.searchQuery = "";
                                root.searchIndex = 0;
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
