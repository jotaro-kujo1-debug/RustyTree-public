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
        if (p[0] === "win" && (p.length === 6 || p.length === 8)
                && !seen[p[1]]) {
            seen[p[1]] = true;
            wins.push({id: p[1], group: p[2], title: p[3],
                       focused: p[4] === "1", surface: p[5],
                       owner: p.length === 8 ? p[6] : "-",
                       kind: p.length === 8 ? p[7] : "top",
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

// Task buttons: top windows only; focused owned/popup
// presses its owner's button (plasma_shell.py mirror).
function taskButtons(state) {
    var pressedOwner = {}, out = [], i, w;
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.focused && w.kind !== "top") pressedOwner[w.owner] = true;
    }
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.kind !== "top") continue;
        out.push({id: w.id, title: w.title, group: w.group,
                  pressed: w.focused || !!pressedOwner[w.id],
                  side: w.side});
    }
    return out;
}
