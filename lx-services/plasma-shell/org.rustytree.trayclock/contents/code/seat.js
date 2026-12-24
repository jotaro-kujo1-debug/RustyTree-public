// Seat state paging, JS mirror of plasma_shell.py (membrane,
// established=false). QML thin over this; routing strings must
// match weston_nest.click_route / start_route exactly.
// Tray (2026-12-24): current win record lengths 6/8/10/12/13
// (owner/kind, modal/geom, grab/min, icon-ref field 13) parse
// same as tasks seat.js; tray-add updates in place keeping
// first position, tray-remove drops (parse_state dict
// semantics); session markers tray:identity/profile/start
// are identity truth, never painted as tray icons.
// Hidden/overflow (2026-12-24): tray-add may carry
// trailing hidden:0|1 (absent = visible/keep, malformed
// record skipped); trayButtons main row excludes hidden,
// trayOverflow is the ^ popup list, trayOverflowClick
// routes a hidden icon, visible/marker/stale refuse.
// Icon-ref (2026-12-24): trailing icon:<ref|-> after
// hidden, win field-13 validation exact (plasma_shell
// mirror; bad/marker/misplaced record skipped whole,
// absent re-add keeps, icon:- clears to "-"); main +
// overflow paint icon, click/context unchanged.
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
                && (p.length === 3 || p.length === 4
                    || p.length === 5)) {
            var icon = null, base = p.length, badIcon = false;
            if (p[p.length - 1].indexOf("icon:") === 0) {
                var r = p[p.length - 1].substring(5);
                base = p.length - 1;
                if ((base !== 3 && base !== 4)
                        || p[1] === "tray:start"
                        || p[1] === "tray:identity"
                        || p[1] === "tray:profile"
                        || (r !== "-" && (!r || r.length > 256
                            || r.trim() !== r
                            || /[\x00-\x1f]/.test(r))))
                    badIcon = true;
                else icon = r;
            } else {
                for (var k = 3; k < p.length; k++)
                    if (p[k].indexOf("icon:") === 0)
                        badIcon = true;
            }
            if (!badIcon && (base === 3
                    || (base === 4
                        && (p[3] === "hidden:0"
                            || p[3] === "hidden:1")))) {
                var found = null;
                for (var j = 0; j < tray.length; j++)
                    if (tray[j].id === p[1]) found = tray[j];
                if (found) {
                    found.title = p[2];
                    if (base === 4)
                        found.hidden = p[3] === "hidden:1";
                    if (icon !== null) found.icon = icon;
                } else tray.push({id: p[1], title: p[2],
                    hidden: base === 4
                        && p[3] === "hidden:1",
                    icon: icon !== null ? icon : "-"});
            }
        } else if (p[0] === "tray-remove" && p.length >= 2) {
            tray = tray.filter(function (t) {
                return t.id !== p[1];
            });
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
function trayButtons(state) {
    // plasma_shell.tray_buttons mirror: seat tray order,
    // session markers + hidden/overflow excluded from
    // the main row, no invented pressed truth.
    return state.tray.filter(function (t) {
        return t.id !== "tray:identity"
            && t.id !== "tray:profile"
            && t.id !== "tray:start"
            && !t.hidden;
    }).map(function (t) {
        return {id: t.id, title: t.title,
                icon_ref: t.icon || "-",
                icon: paintIcon(state, t.icon || "-")};
    });
}
function trayOverflow(state) {
    // plasma_shell.tray_overflow mirror: hidden icons in
    // seat order, markers excluded, empty = no ^ button.
    return state.tray.filter(function (t) {
        return t.hidden && t.id !== "tray:identity"
            && t.id !== "tray:profile"
            && t.id !== "tray:start";
    }).map(function (t) {
        return {id: t.id, title: t.title,
                icon_ref: t.icon || "-",
                icon: paintIcon(state, t.icon || "-")};
    });
}
function trayHiddenCount(state) {
    // plasma_shell.tray_hidden_count mirror.
    return trayOverflow(state).length;
}
function trayOverflowClick(state, trayId) {
    // plasma_shell.tray_overflow_click mirror: marker,
    // stale, and visible (not-hidden) refuse whole.
    if (trayId === "tray:identity"
            || trayId === "tray:profile")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId) {
            if (trayId === "tray:start")
                return "refused stale-tray " + trayId;
            if (!state.tray[i].hidden)
                return "refused not-hidden-tray " + trayId;
            return "tray-click|" + trayId
                + " route=guest-focus";
        }
    return "refused stale-tray " + trayId;
}
function trayContext(state, trayId) {
    // plasma_shell.tray_context mirror: right-click,
    // markers incl. tray:start/stale refuse whole.
    if (trayId === "tray:identity"
            || trayId === "tray:profile"
            || trayId === "tray:start")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId)
            return "tray-context|" + trayId
                + " route=guest-tray";
    return "refused stale-tray " + trayId;
}
function trayOverflowContext(state, trayId) {
    // plasma_shell.tray_overflow_context mirror.
    if (trayId === "tray:identity"
            || trayId === "tray:profile")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId) {
            if (trayId === "tray:start")
                return "refused stale-tray " + trayId;
            if (!state.tray[i].hidden)
                return "refused not-hidden-tray " + trayId;
            return "tray-context|" + trayId
                + " route=guest-tray";
        }
    return "refused stale-tray " + trayId;
}
function trayDblclick(state, trayId) {
    // plasma_shell.tray_dblclick mirror: double-click,
    // markers incl. tray:start/stale refuse whole.
    if (trayId === "tray:identity"
            || trayId === "tray:profile"
            || trayId === "tray:start")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId)
            return "tray-dblclick|" + trayId
                + " route=guest-tray";
    return "refused stale-tray " + trayId;
}
function trayOverflowDblclick(state, trayId) {
    // plasma_shell.tray_overflow_dblclick mirror.
    if (trayId === "tray:identity"
            || trayId === "tray:profile")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId) {
            if (trayId === "tray:start")
                return "refused stale-tray " + trayId;
            if (!state.tray[i].hidden)
                return "refused not-hidden-tray " + trayId;
            return "tray-dblclick|" + trayId
                + " route=guest-tray";
        }
    return "refused stale-tray " + trayId;
}
function trayMiddleclick(state, trayId) {
    // plasma_shell.tray_middleclick mirror:
    // middle-click, markers incl. tray:start/stale
    // refuse whole.
    if (trayId === "tray:identity"
            || trayId === "tray:profile"
            || trayId === "tray:start")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId)
            return "tray-middleclick|" + trayId
                + " route=guest-tray";
    return "refused stale-tray " + trayId;
}
function trayOverflowMiddleclick(state, trayId) {
    // plasma_shell.tray_overflow_middleclick mirror.
    if (trayId === "tray:identity"
            || trayId === "tray:profile")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId) {
            if (trayId === "tray:start")
                return "refused stale-tray " + trayId;
            if (!state.tray[i].hidden)
                return "refused not-hidden-tray " + trayId;
            return "tray-middleclick|" + trayId
                + " route=guest-tray";
        }
    return "refused stale-tray " + trayId;
}
function trayClick(state, trayId) {
    // plasma_shell.tray_click mirror: markers/stale refuse.
    if (trayId === "tray:identity"
            || trayId === "tray:profile")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId)
            return "tray-click|" + trayId + " route=guest-focus";
    return "refused stale-tray " + trayId;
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
function startRoute(state) {
    return state.guestAwake
        ? "start route=host-menu+guest-intent tray-click|tray:start"
        : "start route=host-menu guest-asleep power-on-available";
}
