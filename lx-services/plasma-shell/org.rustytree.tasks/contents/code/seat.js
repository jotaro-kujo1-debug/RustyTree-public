// Seat state paging, JS mirror of plasma_shell.py (membrane,
// established=false). QML thin over this; routing strings must
// match weston_nest.click_route / start_route exactly.
function parseState(text) {
    var wins = [], tray = [], apps = [], guestAwake = false, seen = {}, seenApp = {};
    var lines = text.split("\n");
    for (var i = 0; i < lines.length; i++) {
        var line = lines[i].trim();
        if (!line || line === "established=false") continue;
        var p = line.split("|");
        if (p[0] === "win" && (p.length === 6 || p.length === 8
                || p.length === 10 || p.length === 12
                || p.length === 13)
                && !seen[p[1]]) {
            seen[p[1]] = true;
            wins.push({id: p[1], group: p[2], title: p[3],
                       focused: p[4] === "1", surface: p[5],
                       owner: p.length >= 8 ? p[6] : "-",
                       kind: p.length >= 8 ? p[7] : "top",
                       modal: p.length >= 10 && p[8] === "1",
                       geom: p.length >= 10 ? p[9] : "-",
                       grab: p.length >= 12 && p[10] === "1",
                       minimized: p.length >= 12
                           && p[11] === "1",
                       icon: p.length === 13 && p[12] !== "-"
                           ? p[12] : "-",
                       side: p[1].indexOf("linux:") === 0 ? "linux" : "guest"});
        } else if (p[0] === "tray-add"
                && (p.length === 3
                    || (p.length === 4
                        && (p[3] === "hidden:0"
                            || p[3] === "hidden:1")))) {
            // Hidden/overflow truth carried (2026-12-24
            // trayclock mirror); malformed skipped.
            tray.push({id: p[1], title: p[2],
                       hidden: p.length === 4
                           && p[3] === "hidden:1"});
        } else if (p[0] === "app" && p.length === 10
                && !seenApp[p[1]]) {
            seenApp[p[1]] = true;
            apps.push({id: p[1], icon: p[3]});
        } else if (p[0] === "guest") {
            guestAwake = p[1] === "awake";
        }
    }
    return {windows: wins, tray: tray, apps: apps, guestAwake: guestAwake};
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
function winById(state, id) {
    for (var i = 0; i < state.windows.length; i++)
        if (state.windows[i].id === id)
            return state.windows[i];
    return null;
}
function hidden(state, recordId) {
    // Owned/popup under minimized owner (svc86 mirror).
    var cur = recordId, seen = {};
    seen[cur] = true;
    for (;;) {
        var w = winById(state, cur);
        if (!w || w.kind === "top") return false;
        if (seen[w.owner]) return false;
        var o = winById(state, w.owner);
        if (!o) return false;
        if (o.minimized) return true;
        seen[w.owner] = true;
        cur = w.owner;
    }
}
function restoreChain(state, target) {
    var out = [], cur = target, seen = {};
    while (!seen[cur]) {
        seen[cur] = true;
        var w = winById(state, cur);
        if (!w) break;
        if (w.minimized) out.push(cur);
        if (w.kind === "top") break;
        cur = w.owner;
    }
    return out.reverse();
}
function dismissRoute(state, recordId) {
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "popup") return "refused bad-dismiss";
    if (!w.grab) return "refused not-grabbed";
    return "dismiss " + recordId
        + " route=guest-dismiss grab=1";
}
function clickRoute(state, recordId) {
    // Task-button toggle (plasma_shell.py mirror):
    // focused top, not minimized, no modal child ->
    // task minimize toggle=1 (guest kind 5 / kwin
    // minimize); minimized restores, modal takes click.
    for (var i = 0; i < state.windows.length; i++) {
        if (state.windows[i].id === recordId) {
            var w = state.windows[i];
            if (recordId.indexOf("linux:") === 0)
                return w.focused && w.kind === "top"
                    ? "task minimize " + recordId
                        + " route=kwin-minimize toggle=1"
                    : "click " + recordId + " route=kwin-raise";
            var target = modalTarget(state, recordId);
            if (target === null) return "refused modal-cycle";
            if (target === recordId && w.focused
                    && w.kind === "top" && !w.minimized)
                return "task minimize " + recordId
                    + " route=guest-minimize toggle=1";
            var restore = restoreChain(state, target);
            var suffix = restore.length
                ? " restore=[" + restore.join(",") + "]" : "";
            return target !== recordId
                ? "click " + recordId
                    + " route=guest-focus-modal modal=" + target
                    + suffix
                : "click " + recordId + " route=guest-focus"
                    + suffix;
        }
    }
    return "refused stale-window " + recordId;
}
// Classic task-button right-click menu (plasma_shell.py
// task_menu/task_menu_route mirror exact): Restore/
// Minimize/Close, guest minimized truth decides enabled,
// modal child disables Close, linux records carry no
// minimized field so both stay enabled kwin-side.
function taskMenu(state, recordId) {
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "top")
        return "refused not-task-window " + recordId;
    var target = modalTarget(state, recordId);
    if (target === null) return "refused modal-cycle";
    var linux = w.side === "linux";
    return [
        {action: "restore", label: "Restore",
         enabled: linux || !!w.minimized},
        {action: "minimize", label: "Minimize",
         enabled: linux || !w.minimized},
        {action: "close", label: "Close",
         enabled: target === recordId}];
}
function taskMenuRoute(state, recordId, action) {
    if (action !== "restore" && action !== "minimize"
            && action !== "close")
        return "refused bad-task-action " + action;
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "top")
        return "refused not-task-window " + recordId;
    if (w.side === "linux")
        return "task " + action + " " + recordId
            + " route=kwin-" + action;
    var target = modalTarget(state, recordId);
    if (target === null) return "refused modal-cycle";
    var modal = target !== recordId ? " modal=" + target : "";
    if (action === "restore") {
        if (!w.minimized)
            return "refused not-minimized " + recordId;
        var restore = restoreChain(state, target);
        var suffix = restore.length
            ? " restore=[" + restore.join(",") + "]" : "";
        return "task restore " + recordId
            + " route=guest-restore" + modal + suffix;
    }
    if (action === "minimize") {
        if (w.minimized)
            return "refused already-minimized " + recordId;
        return "task minimize " + recordId
            + " route=guest-minimize" + modal;
    }
    if (target !== recordId)
        return "refused modal-open modal=" + target;
    return "task close " + recordId + " route=guest-close";
}
function startRoute(state) {
    return state.guestAwake
        ? "start route=host-menu+guest-intent tray-click|tray:start"
        : "start route=host-menu guest-asleep power-on-available";
}

// Task buttons: top windows only; focused owned/popup
// presses its owner's button (plasma_shell.py mirror).
function paintIcon(state, ref) {
    // plasma_shell.paint_icon mirror: win-<group> is guest
    // identity, not a freedesktop name; resolve through
    // catalog app id=<group> paintable icon, else "-"
    // (QML window fallback). Non-win refs pass exact.
    if (!ref || ref === "-") return "-";
    if (ref.indexOf("win-") === 0) {
        var group = ref.substring(4), apps = state.apps || [];
        for (var i = 0; i < apps.length; i++)
            if (apps[i].id === group) {
                var ci = apps[i].icon || "-";
                return ci !== "-"
                    && ci.indexOf("win-") !== 0 ? ci : "-";
            }
        return "-";
    }
    return ref;
}
function catalogIcon(state, group) {
    var apps = state.apps || [];
    for (var i = 0; i < apps.length; i++)
        if (apps[i].id === group) return apps[i].icon || "-";
    return "-";
}
function taskButtons(state) {
    var pressedOwner = {}, out = [], i, w;
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.focused && w.kind !== "top"
                && !hidden(state, w.id))
            pressedOwner[w.owner] = true;
    }
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.kind !== "top") continue;
        var rawIcon = w.icon && w.icon !== "-"
            ? w.icon : catalogIcon(state, w.group);
        out.push({id: w.id, title: w.title, group: w.group,
                  icon_ref: rawIcon,
                  icon: paintIcon(state, rawIcon),
                  pressed: (w.focused || !!pressedOwner[w.id])
                      && !w.minimized,
                  side: w.side});
    }
    return out;
}
