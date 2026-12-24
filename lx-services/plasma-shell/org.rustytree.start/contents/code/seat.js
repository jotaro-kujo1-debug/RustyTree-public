// Seat state paging, JS mirror of plasma_shell.py (membrane,
// established=false). QML thin over this; routing strings must
// match weston_nest.click_route / start_route exactly.
// Start menu (2026-12-24): svc88 app records paint the menu
// with the same icon-ref task buttons fall back to, plus
// running/pressed truth from win groups; click emits the
// 'launch <id> [side=host|guest]' record shell_bridge.sink
// already consumes (svc89 launch split decides there).
function parseState(text) {
    var wins = [], tray = [], apps = [], guestAwake = false;
    var seen = {}, seenApp = {};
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
                       minimized: p.length >= 12
                           && p[11] === "1",
                       icon: p.length === 13 && p[12] !== "-"
                           ? p[12] : "-",
                       side: p[1].indexOf("linux:") === 0 ? "linux" : "guest"});
        } else if (p[0] === "app" && p.length === 10
                && (p[9] === "0" || p[9] === "1")
                && !seenApp[p[1]]) {
            seenApp[p[1]] = true;
            apps.push({id: p[1], name: p[2], icon: p[3],
                       sides: p[5].split("+"), preferred: p[6],
                       start: p[9] === "1"});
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
        } else if (p[0] === "guest") {
            guestAwake = p[1] === "awake";
        }
    }
    return {windows: wins, tray: tray, apps: apps,
            guestAwake: guestAwake};
}
function winById(state, id) {
    for (var i = 0; i < state.windows.length; i++)
        if (state.windows[i].id === id)
            return state.windows[i];
    return null;
}
function hidden(state, recordId) {
    // Owned/popup under minimized owner (tasks seat.js copy).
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
    // Top windows only; focused owned/popup presses its
    // owner's button (tasks seat.js / plasma_shell mirror).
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
function menuEntries(state) {
    // plasma_shell.start_menu mirror: start apps, name order,
    // running = top win group is the app, pressed = that
    // group's task button pressed (same truth both faces).
    var running = {}, pressed = {}, i, w, buttons;
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.kind === "top") running[w.group] = true;
    }
    buttons = taskButtons(state);
    for (i = 0; i < buttons.length; i++)
        if (buttons[i].pressed) pressed[buttons[i].group] = true;
    return state.apps.filter(function (a) { return a.start; })
        .sort(function (a, b) {
            var x = a.name.toLowerCase(), y = b.name.toLowerCase();
            return x < y ? -1 : (x > y ? 1 : 0);
        })
        .map(function (a) {
            return {id: a.id, label: a.name, icon_ref: a.icon,
                    icon: paintIcon(state, a.icon),
                    sides: a.sides, preferred: a.preferred,
                    running: !!running[a.id],
                    pressed: !!pressed[a.id]};
        });
}
function menuMarker(appId) {
    // Identity/profile/Start markers are session truth,
    // not apps (plasma_shell MENU_MARKERS mirror).
    return appId === "tray:start"
        || appId === "tray:identity"
        || appId === "tray:profile";
}
function menuEntry(state, appId) {
    var entries = menuEntries(state), i, e = null;
    for (i = 0; i < entries.length; i++)
        if (entries[i].id === String(appId).toLowerCase())
            e = entries[i];
    return e;
}
function menuClickRoute(state, appId, side) {
    if (menuMarker(appId))
        return "refused marker-app " + appId;
    var e = menuEntry(state, appId);
    if (!e) return "refused stale-app " + appId;
    if (!side) return "launch " + e.id;
    if (e.sides.indexOf(side) < 0)
        return "refused side-unavailable " + e.id + " " + side;
    return "launch " + e.id + " side=" + side;
}
function menuContext(state, appId) {
    // plasma_shell.start_menu_context mirror: plain
    // Open here / Open in guest, enabled = catalog
    // sides (+ guest awake for guest), marker/stale
    // refusal string.
    if (menuMarker(appId))
        return "refused marker-app " + appId;
    var e = menuEntry(state, appId);
    if (!e) return "refused stale-app " + appId;
    return [
        {action: "host", label: "Open here",
         enabled: e.sides.indexOf("host") >= 0},
        {action: "guest", label: "Open in guest",
         enabled: e.sides.indexOf("guest") >= 0
             && !!state.guestAwake}];
}
function menuContextRoute(state, appId, action) {
    // plasma_shell.menu_context_route mirror: explicit
    // side always carried, bad action / asleep guest
    // refuse exact, claim never trusted.
    if (action !== "host" && action !== "guest")
        return "refused bad-launch-side " + action;
    var route = menuClickRoute(state, appId, action);
    if (route.indexOf("refused") === 0) return route;
    if (action === "guest" && !state.guestAwake)
        return "refused guest-asleep "
            + menuEntry(state, appId).id
            + " power-on-available";
    return route;
}
function clickRoute(state, recordId) {
    // Task-button toggle basic mirror (focused top, not
    // minimized -> task minimize toggle=1); modal truth
    // is not parsed in this widget, sink recomputes the
    // exact route from seat state, claim never trusted.
    for (var i = 0; i < state.windows.length; i++) {
        var w = state.windows[i];
        if (w.id === recordId) {
            if (w.focused && w.kind === "top"
                    && !w.minimized)
                return "task minimize " + recordId
                    + (recordId.indexOf("linux:") === 0
                        ? " route=kwin-minimize toggle=1"
                        : " route=guest-minimize toggle=1");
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
function startButton(state, expanded) {
    // plasma_shell.start_button mirror: pressed = menu
    // expanded (same pressed paint as task buttons),
    // guestAwake is seat truth, route is startRoute.
    return {label: "start", pressed: !!expanded,
            guestAwake: !!state.guestAwake,
            route: startRoute(state)};
}
