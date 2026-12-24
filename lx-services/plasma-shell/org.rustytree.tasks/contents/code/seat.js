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
        if (p[0] === "win" && (p.length === 6 || p.length === 8
                || p.length === 10) && !seen[p[1]]) {
            seen[p[1]] = true;
            wins.push({id: p[1], group: p[2], title: p[3],
                       focused: p[4] === "1", surface: p[5],
                       owner: p.length >= 8 ? p[6] : "-",
                       kind: p.length >= 8 ? p[7] : "top",
                       modal: p.length === 10 && p[8] === "1",
                       geom: p.length === 10 ? p[9] : "-",
                       side: p[1].indexOf("linux:") === 0 ? "linux" : "guest"});
        } else if (p[0] === "tray-add" && p.length === 3) {
            tray.push({id: p[1], title: p[2]});
        } else if (p[0] === "guest") {
            guestAwake = p[1] === "awake";
        }
    }
    return {windows: wins, tray: tray, guestAwake: guestAwake};
}
function modalTarget(state, recordId) {
    // Modal descendant, recordId itself when no modal
    // child, null on owner cycle (plasma_shell mirror).
    var cur = recordId, seen = {}, i, child;
    seen[cur] = true;
    for (;;) {
        child = null;
        for (i = 0; i < state.windows.length; i++) {
            var w = state.windows[i];
            if (w.modal && w.owner === cur
                    && (child === null || w.id < child))
                child = w.id;
        }
        if (child === null) return cur;
        if (seen[child]) return null;
        seen[child] = true;
        cur = child;
    }
}
function clickRoute(state, recordId) {
    for (var i = 0; i < state.windows.length; i++) {
        if (state.windows[i].id === recordId) {
            if (recordId.indexOf("linux:") === 0)
                return "click " + recordId + " route=kwin-raise";
            var target = modalTarget(state, recordId);
            if (target === null) return "refused modal-cycle";
            return target !== recordId
                ? "click " + recordId
                    + " route=guest-focus-modal modal=" + target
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
