// Seat state paging, JS mirror of plasma_shell.py (membrane,
// established=false). QML thin over this; routing strings must
// match weston_nest.click_route / start_route exactly.
function parseState(text) {
    var wins = [], tray = [], guestAwake = false, seen = {};
    var lines = text.split("\n");
    for (var i = 0; i < lines.length; i++) {
        var line = lines[i].trim();
        if (!line || line === "established=false") continue;
        var p = line.split("|");
        if (p[0] === "win" && p.length === 6 && !seen[p[1]]) {
            seen[p[1]] = true;
            wins.push({id: p[1], group: p[2], title: p[3],
                       focused: p[4] === "1", surface: p[5],
                       side: p[1].indexOf("linux:") === 0 ? "linux" : "guest"});
        } else if (p[0] === "tray-add" && p.length === 3) {
            tray.push({id: p[1], title: p[2]});
        } else if (p[0] === "guest") {
            guestAwake = p[1] === "awake";
        }
    }
    return {windows: wins, tray: tray, guestAwake: guestAwake};
}
function clickRoute(state, recordId) {
    for (var i = 0; i < state.windows.length; i++) {
        if (state.windows[i].id === recordId) {
            return recordId.indexOf("linux:") === 0
                ? "click " + recordId + " route=kwin-raise"
                : "click " + recordId + " route=guest-focus";
        }
    }
    return "refused stale-window " + recordId;
}
function startRoute(state) {
    return state.guestAwake
        ? "start route=host-menu+guest-intent tray-click|tray:start"
        : "start route=host-menu guest-asleep power-on-available";
}
