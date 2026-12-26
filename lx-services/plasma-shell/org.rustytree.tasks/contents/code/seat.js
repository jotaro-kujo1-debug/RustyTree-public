// Seat state paging, JS mirror of plasma_shell.py (membrane,
// established=false). QML thin over this; routing strings must
// match weston_nest.click_route / start_route exactly.
// Taskbar empty-area right-click (2026-12-24):
// taskbarMenu/taskbarContext/taskbarMenuRoute mirror
// plasma_shell exact -- Show the desktop (existing
// per-window minimize verbs, targets exact) +
// Taskbar settings host token only; no Cascade/Tile/
// Task Manager (no seat truth, refused whole).
function parseState(text) {
    var wins = [], tray = [], apps = [], guestAwake = false, seen = {}, seenApp = {}, pins = {}, jumps = {}, mru = null, taskOrder = null, badges = {};
    var lines = text.split("\n");
    for (var i = 0; i < lines.length; i++) {
        var line = lines[i].trim();
        if (!line || line === "established=false") continue;
        var p = line.split("|");
        // Task-button tooltip (2026-12-24): trailing
        // tooltip:<text|-> strips first (plasma mirror;
        // bad/misplaced/non-top skipped whole, "-"/absent
        // = no hover text, never exe/group label).
        var wtt = "-", badWin = false;
        if (p[0] === "win") {
            if (p[p.length - 1].indexOf("tooltip:") === 0) {
                var wr = p[p.length - 1].substring(8);
                if ((p.length - 1 !== 6 && p.length - 1 !== 8
                        && p.length - 1 !== 10
                        && p.length - 1 !== 12
                        && p.length - 1 !== 13
                        && p.length - 1 !== 14
                        && p.length - 1 !== 15
                        && p.length - 1 !== 16)
                        || (wr !== "-" && (!wr
                            || wr.length > 128
                            || wr.trim() !== wr
                            || /[\x00-\x1f]/.test(wr))))
                    badWin = true;
                else wtt = wr;
                p = p.slice(0, p.length - 1);
                if (wtt !== "-" && p.length >= 8
                        && p[7] !== "top")
                    badWin = true;
            } else {
                for (var wk = 4; wk < p.length; wk++)
                    if (p[wk].indexOf("tooltip:") === 0)
                        badWin = true;
            }
        }
        if (!badWin && p[0] === "win" && (p.length === 6 || p.length === 8
                || p.length === 10 || p.length === 12
                || p.length === 13
                || p.length === 14
                || p.length === 15
                || p.length === 16)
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
                       maximized: p.length >= 14
                           && p[13] === "max:1",
                       // Attention truth field 15
                       // (plasma_shell mirror).
                       flashing: p.length >= 15
                           && p[14] === "flash:1",
                       // Fullscreen truth field 16
                       // (2026-12-25 weave, guest fs=
                       // mirror; task button carries it).
                       fullscreen: p.length === 16
                           && p[15] === "fs:1",
                       tooltip: wtt,
                       icon: p.length >= 13 && p[12] !== "-"
                           ? p[12] : "-",
                       side: p[1].indexOf("linux:") === 0 ? "linux" : "guest"});
        } else if (p[0] === "tray-add"
                && p.length >= 3 && p.length <= 7) {
            // Hidden/icon/px/tooltip truth carried
            // (2026-12-24 trayclock mirror exact:
            // trailing px:<-|16:<hex>> after icon,
            // tooltip:<text|-> after px,
            // bad/marker/misplaced skipped whole);
            // markers stay 3-field identity truth.
            var tt = "-", ic = "-", pxv = "-",
                badTray = false;
            if (p[p.length - 1].indexOf("tooltip:") === 0) {
                var tr = p[p.length - 1].substring(8);
                if ((p.length - 1 !== 3 && p.length - 1 !== 4
                        && p.length - 1 !== 5
                        && p.length - 1 !== 6)
                        || p[1] === "tray:start"
                        || p[1] === "tray:identity"
                        || p[1] === "tray:profile"
                        || (tr !== "-" && (!tr
                            || tr.length > 128
                            || tr.trim() !== tr
                            || /[\x00-\x1f]/.test(tr))))
                    badTray = true;
                else tt = tr;
                p = p.slice(0, p.length - 1);
            } else {
                for (var tk = 3; tk < p.length; tk++)
                    if (p[tk].indexOf("tooltip:") === 0)
                        badTray = true;
            }
            if (!badTray
                    && p[p.length - 1].indexOf("px:") === 0) {
                var pr = p[p.length - 1].substring(3);
                if ((p.length - 1 !== 3 && p.length - 1 !== 4
                        && p.length - 1 !== 5)
                        || p[1] === "tray:start"
                        || p[1] === "tray:identity"
                        || p[1] === "tray:profile"
                        || (pr !== "-"
                            && !/^16:[0-9a-f]{2048}$/.test(pr)))
                    badTray = true;
                else pxv = pr;
                p = p.slice(0, p.length - 1);
            } else if (!badTray) {
                for (var pk = 3; pk < p.length; pk++)
                    if (p[pk].indexOf("px:") === 0)
                        badTray = true;
            }
            if (!badTray
                    && p[p.length - 1].indexOf("icon:") === 0) {
                var ir = p[p.length - 1].substring(5);
                if ((p.length - 1 !== 3 && p.length - 1 !== 4)
                        || p[1] === "tray:start"
                        || p[1] === "tray:identity"
                        || p[1] === "tray:profile"
                        || (ir !== "-" && (!ir
                            || ir.length > 256
                            || ir.trim() !== ir
                            || /[\x00-\x1f]/.test(ir))))
                    badTray = true;
                else ic = ir;
                p = p.slice(0, p.length - 1);
            } else if (!badTray) {
                for (var ik = 3; ik < p.length; ik++)
                    if (p[ik].indexOf("icon:") === 0)
                        badTray = true;
            }
            if (!badTray && (p.length === 3
                    || (p.length === 4
                        && (p[3] === "hidden:0"
                            || p[3] === "hidden:1"))))
                tray.push({id: p[1], title: p[2],
                           hidden: p.length === 4
                               && p[3] === "hidden:1",
                           icon: ic, px: pxv,
                           tooltip: tt});
        } else if (p[0] === "app" && p.length === 10
                && !seenApp[p[1]]) {
            seenApp[p[1]] = true;
            apps.push({id: p[1], name: p[2], icon: p[3],
                       sides: p[5].split("+"),
                       preferred: p[6],
                       start: p[9] === "1"});
        } else if ((p[0] === "pin-add"
                    || p[0] === "pin-update")
                && p.length === 3) {
            // Pinned truth (2026-12-24, plasma mirror):
            // catalog grammar id, markers never, order
            // canonical 0..63 unique; bad/dup/stale
            // skipped whole, never invented paint.
            var po = p[2], pok = /^[0-9]+$/.test(po)
                && !(po.length > 1 && po[0] === "0")
                && parseInt(po, 10) < 64
                && p[1].length <= 64
                && /^[a-z0-9][a-z0-9._-]*$/.test(p[1]);
            if (pok) {
                var ord = parseInt(po, 10), dupOrd = false;
                for (var pk2 in pins)
                    if (pk2 !== p[1] && pins[pk2] === ord)
                        dupOrd = true;
                if (!dupOrd
                        && (p[0] === "pin-update"
                            ? pins[p[1]] !== undefined
                            : pins[p[1]] === undefined)
                        && Object.keys(pins).length < 64)
                    pins[p[1]] = ord;
            }
        } else if (p[0] === "pin-remove"
                && p.length === 2) {
            delete pins[p[1]];
        } else if ((p[0] === "jump-add"
                    || p[0] === "jump-remove")) {
            // Jump List truth (2026-12-24, plasma
            // mirror): key app|section|order, section
            // pinned/recent/custom/task, order canonical
            // 0..15, label 1..128 target 1..256 trim/
            // no-control, cap 64, re-add updates in
            // place; bad/stale skipped whole here
            // (sink/python refuse whole), never
            // invented paint. Target carried in state
            // only; paint/click use the key exact.
            var jok = p.length === (p[0] === "jump-add"
                        ? 6 : 4)
                && p[1].length <= 64
                && /^[a-z0-9][a-z0-9._-]*$/.test(p[1])
                && (p[2] === "pinned" || p[2] === "recent"
                    || p[2] === "custom"
                    || p[2] === "task")
                && /^[0-9]+$/.test(p[3])
                && !(p[3].length > 1 && p[3][0] === "0")
                && parseInt(p[3], 10) < 16;
            if (jok && p[0] === "jump-add")
                jok = !!p[4] && p[4].length <= 128
                    && p[4].trim() === p[4]
                    && !/[\x00-\x1f]/.test(p[4])
                    && !!p[5] && p[5].length <= 256
                    && p[5].trim() === p[5]
                    && !/[\x00-\x1f]/.test(p[5]);
            if (jok) {
                var jkey = p[1] + "|" + p[2] + "|" + p[3];
                if (p[0] === "jump-remove")
                    delete jumps[jkey];
                else if (jumps[jkey] !== undefined
                        || Object.keys(jumps).length < 64)
                    jumps[jkey] = {app: p[1],
                        section: p[2],
                        order: parseInt(p[3], 10),
                        label: p[4], target: p[5]};
            }
        } else if (p[0] === "mru") {
            // Alt-Tab focus history (2026-12-24,
            // plasma_shell mirror): one line, top ids
            // most-recent-first; second line = bad,
            // existence/top checked after the loop,
            // bad history paints as no history here
            // (sink/python refuse whole).
            mru = mru === null ? p.slice(1) : false;
        } else if (p[0] === "task-order") {
            // Drag-reorder order truth (2026-12-24,
            // plasma_shell mirror): one line, top ids
            // in painted button order; second line =
            // bad, existence/top checked after the
            // loop, bad order paints as state order
            // here (sink/python refuse whole).
            taskOrder = taskOrder === null
                ? p.slice(1) : false;
        } else if (p[0] === "route-badge") {
            // svc89 agreed-route paint (2026-12-24,
            // plasma mirror): bad/dup/wrong-mode
            // skipped whole (badges=false clears all
            // paint); catalog/side check after loop.
            var bmode = p[2] === "host" ? "instant-local"
                : p[2] === "guest" ? "warm-guest" : "";
            if (badges === false || p.length !== 4
                    || p[1].length > 64
                    || !/^[a-z0-9][a-z0-9._-]*$/.test(p[1])
                    || p[3] !== bmode || badges[p[1]])
                badges = false;
            else badges[p[1]] = {id: p[1], side: p[2],
                                 mode: p[3]};
        } else if (p[0] === "guest") {
            guestAwake = p[1] === "awake";
        }
    }
    if (mru) {
        var topIds = {}, mruSeen = {}, mruOk = mru.length <= 128;
        for (var mi = 0; mi < wins.length; mi++)
            if (wins[mi].kind === "top")
                topIds[wins[mi].id] = true;
        for (var mj = 0; mj < mru.length; mj++) {
            var mx = mru[mj];
            if (!topIds[mx] || mruSeen[mx] || mx.length > 64
                    || mx.trim() !== mx
                    || /[\x00-\x1f]/.test(mx))
                mruOk = false;
            mruSeen[mx] = true;
        }
        if (!mruOk) mru = [];
    } else mru = [];
    if (taskOrder) {
        var toTop = {}, toSeen = {},
            toOk = taskOrder.length > 0
                && taskOrder.length <= 128;
        for (var ti = 0; ti < wins.length; ti++)
            if (wins[ti].kind === "top")
                toTop[wins[ti].id] = true;
        for (var tj = 0; tj < taskOrder.length; tj++) {
            var tx = taskOrder[tj];
            if (!toTop[tx] || toSeen[tx] || tx.length > 64
                    || tx.trim() !== tx
                    || /[\x00-\x1f]/.test(tx))
                toOk = false;
            toSeen[tx] = true;
        }
        if (!toOk) taskOrder = [];
    } else taskOrder = [];
    var pinList = Object.keys(pins).map(function (id) {
        return {id: id, order: pins[id]};
    }).sort(function (a, b) { return a.order - b.order; });
    var badgeList = [];
    if (badges) {
        var badgeOk = true;
        for (var bk in badges) {
            var bapp = null;
            for (var bai = 0; bai < apps.length; bai++)
                if (apps[bai].id === bk) bapp = apps[bai];
            if (!bapp
                    || bapp.sides.indexOf(badges[bk].side) < 0)
                badgeOk = false;
        }
        if (badgeOk)
            badgeList = Object.keys(badges).sort().map(
                function (id) { return badges[id]; });
    }
    return {windows: wins, tray: tray, apps: apps,
            pins: pinList,
            routeBadges: badgeList,
            jumps: Object.keys(jumps).map(
                function (k) { return jumps[k]; }),
            mru: mru,
            taskOrder: taskOrder,
            guestAwake: guestAwake};
}
function routeBadge(state, appId) {
    // plasma_shell.route_badge mirror: agreed svc89
    // route or null, never a guessed side.
    var list = state.routeBadges || [], i;
    for (i = 0; i < list.length; i++)
        if (list[i].id === appId) return list[i];
    return null;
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
// Minimize/Maximize/Pin-or-Unpin/Close, guest min/max
// truth decides,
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
    // Pin/Unpin from the task button (plasma_shell
    // mirror exact): app = window group, enabled iff
    // pinRoute/unpinRoute succeeds exact; linux
    // window of a dual-side app pins the guest row.
    var app = (w.group || "").toLowerCase(), pinned = false;
    var pins = state.pins || [], i;
    for (i = 0; i < pins.length; i++)
        if (pins[i].id === app) pinned = true;
    var pinAction = pinned ? "unpin" : "pin";
    var pinOk = (pinned ? unpinRoute(state, app)
                        : pinRoute(state, app))
                    .indexOf("refused") !== 0;
    return [
        {action: "restore", label: "Restore",
         enabled: linux || !!w.minimized
                            || !!w.maximized},
        {action: "minimize", label: "Minimize",
         enabled: linux || !w.minimized},
        {action: "maximize", label: "Maximize",
         enabled: linux || (!w.minimized
                            && !w.maximized)},
        {action: pinAction,
         label: pinned ? "Unpin from taskbar"
                       : "Pin to taskbar",
         enabled: pinOk},
        {action: "close", label: "Close",
         enabled: target === recordId}];
}
function taskMenuRoute(state, recordId, action) {
    if (action !== "restore" && action !== "minimize"
            && action !== "maximize"
            && action !== "pin" && action !== "unpin"
            && action !== "close")
        return "refused bad-task-action " + action;
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "top")
        return "refused not-task-window " + recordId;
    if (action === "pin" || action === "unpin") {
        var app = (w.group || "").toLowerCase();
        var r = action === "pin" ? pinRoute(state, app)
                                 : unpinRoute(state, app);
        if (r.indexOf("refused") === 0) return r;
        return "task " + action + " " + recordId
            + " route=guest-" + action + " app=" + app;
    }
    if (w.side === "linux")
        return "task " + action + " " + recordId
            + " route=kwin-" + action;
    var target = modalTarget(state, recordId);
    if (target === null) return "refused modal-cycle";
    var modal = target !== recordId ? " modal=" + target : "";
    if (action === "restore") {
        if (!w.minimized && !w.maximized)
            return "refused not-restorable " + recordId;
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
    if (action === "maximize") {
        if (w.minimized)
            return "refused already-minimized " + recordId;
        if (w.maximized)
            return "refused already-maximized " + recordId;
        return "task maximize " + recordId
            + " route=guest-maximize" + modal;
    }
    if (target !== recordId)
        return "refused modal-open modal=" + target;
    return "task close " + recordId + " route=guest-close";
}
// Task-button middle-click / Shift-click new instance
// (plasma_shell.py task_new_instance_route mirror
// exact): app id is the win group (guest sanitize_group
// exe basename = kind-11 launch registry id shape,
// linux resourceClass = catalog id), guest rides svc86
// launch kind 11, linux rides svc89 host launch in the
// sink; stale/owned/popup/bad group refuse whole.
function taskNewInstanceRoute(state, recordId) {
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "top")
        return "refused not-task-window " + recordId;
    var app = (w.group || "").toLowerCase();
    if (app.length > 64
            || !/^[a-z0-9][a-z0-9._-]*$/.test(app))
        return "refused bad-app-group " + w.group;
    var side = w.side === "linux" ? "host" : "guest";
    return "task-new-instance " + recordId
        + " route=" + side + "-launch app=" + app;
}
// Taskbar button click classification (plasma_shell.py
// task_click_kind mirror exact, task + pinned alike):
// middle (Shift or not) and Shift+left = new-instance,
// right (Shift or not, classic window menu) = menu,
// plain left = click; unknown button / non-bool shift
// refuses bad-click-kind whole.
function taskClickKind(button, shift) {
    if (typeof shift !== "boolean"
            || (button !== "left" && button !== "middle"
                && button !== "right"))
        return "refused bad-click-kind " + button;
    if (button === "middle"
            || (button === "left" && shift))
        return "new-instance";
    if (button === "right") return "menu";
    return "click";
}
// Taskbar Jump List (plasma_shell.py jump_list /
// jump_route mirror exact): guest profile truth,
// markers gate paint whole, classic section order
// Pinned/Recent/Custom/Tasks then guest order, asleep
// paints disabled; click carries the key only,
// guest kind 16 executes its originated target.
function jumpList(state, appId) {
    if (!pinMarkersOk(state)) return [];
    var app = (appId || "").toLowerCase();
    var rank = {pinned: 0, recent: 1, custom: 2, task: 3};
    return (state.jumps || []).filter(function (j) {
        return j.app === app;
    }).sort(function (a, b) {
        return rank[a.section] - rank[b.section]
            || a.order - b.order;
    }).map(function (j) {
        return {action: "jump", app: j.app,
                section: j.section, order: j.order,
                label: j.label,
                enabled: !!state.guestAwake};
    });
}
function jumpRoute(state, appId, section, order) {
    if (appId === "tray:start"
            || appId === "tray:identity"
            || appId === "tray:profile")
        return "refused marker-app " + appId;
    var refusal = pinMarkerRefusal(state);
    if (refusal) return refusal;
    var app = (appId || "").toLowerCase();
    if ((section !== "pinned" && section !== "recent"
            && section !== "custom"
            && section !== "task")
            || typeof order !== "number"
            || order % 1 !== 0 || order < 0 || order >= 16)
        return "refused bad-jump " + app + " " + section
            + " " + order;
    var found = false, jumps = state.jumps || [];
    for (var i = 0; i < jumps.length; i++)
        if (jumps[i].app === app
                && jumps[i].section === section
                && jumps[i].order === order)
            found = true;
    if (!found)
        return "refused stale-jump " + app + " "
            + section + " " + order;
    if (!state.guestAwake)
        return "refused guest-asleep " + app
            + " power-on-available";
    return "jump " + app + " " + section + " " + order
        + " route=guest-jump";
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
                  flashing: !!w.flashing,
                  fullscreen: !!w.fullscreen,
                  tooltip: w.tooltip || "-",
                  side: w.side});
    }
    // Drag-reorder paint (plasma_shell mirror):
    // task-order ids in stored order first,
    // unlisted top windows after in state order;
    // order = painted rank both faces show.
    var rank = {}, stored = state.taskOrder || [];
    for (i = 0; i < stored.length; i++)
        rank[stored[i]] = i;
    out.sort(function (a, b) {
        var ra = rank[a.id], rb = rank[b.id];
        if (ra !== undefined && rb !== undefined)
            return ra - rb;
        if (ra !== undefined) return -1;
        if (rb !== undefined) return 1;
        return 0;
    });
    for (i = 0; i < out.length; i++) out[i].order = i;
    return out;
}

// Drag-reorder commit (plasma_shell
// task_reorder_route mirror exact): full painted
// order after moving recordId to index; stale/
// non-top/bad index/own-slot drop refuse whole.
function taskReorderRoute(state, recordId, index) {
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "top")
        return "refused not-task-window " + recordId;
    var buttons = taskButtons(state), order = [], i;
    for (i = 0; i < buttons.length; i++)
        order.push(buttons[i].id);
    if (typeof index !== "number"
            || Math.floor(index) !== index
            || index < 0 || index >= order.length)
        return "refused bad-task-order-index " + index;
    if (order[index] === recordId)
        return "refused task-order-unchanged " + recordId;
    order.splice(order.indexOf(recordId), 1);
    order.splice(index, 0, recordId);
    return "task-reorder " + recordId
        + " index=" + index
        + " route=seat-task-order order=["
        + order.join(",") + "]";
}

// Task-button hover tooltip (plasma_shell.task_tooltip
// mirror exact): real full-title text or "-" none
// known; marker/stale/non-top refuse whole so a gone
// window shows nothing, label never faked as hover.
function taskTooltip(state, recordId) {
    if (recordId === "tray:identity"
            || recordId === "tray:profile"
            || recordId === "tray:start")
        return "refused marker-tray " + recordId;
    var w = winById(state, recordId);
    if (!w) return "refused stale-window " + recordId;
    if (w.kind !== "top")
        return "refused not-task-window " + recordId;
    return w.tooltip || "-";
}

// Taskbar empty-area right-click menu (plasma_shell
// taskbar_menu/taskbar_context_route/
// taskbar_menu_route mirror exact): backed entries
// only, Show the desktop targets = top windows,
// guest already-minimized excluded, linux included
// (no minimized field, KWin script idempotent),
// modal cycle refuses whole, marker/bad/unbacked
// action refuses whole, host entry no guest intent.
function showDesktopTargets(state) {
    var out = [];
    for (var i = 0; i < state.windows.length; i++) {
        var w = state.windows[i];
        if (w.kind !== "top") continue;
        if (w.side !== "linux" && w.minimized) continue;
        if (w.side !== "linux") {
            var r = taskMenuRoute(state, w.id, "minimize");
            if (r.indexOf("refused") === 0) return r;
        }
        out.push(w.id);
    }
    return out;
}
function taskbarMenu(state) {
    var t = showDesktopTargets(state);
    return [
        {action: "show-desktop",
         label: "Show the desktop",
         enabled: typeof t !== "string" && t.length > 0},
        {action: "taskbar-settings",
         label: "Taskbar settings", enabled: true}];
}
function taskbarContext(state, expanded) {
    return "taskbar-context route=host-taskbar-menu open="
        + (expanded ? "1" : "0");
}
function taskbarMenuRoute(state, action) {
    if (action === "tray:start"
            || action === "tray:identity"
            || action === "tray:profile")
        return "refused marker-taskbar " + action;
    if (action === "taskbar-settings")
        return "taskbar-menu taskbar-settings"
            + " route=host-taskbar-settings";
    if (action !== "show-desktop")
        return "refused bad-taskbar-action " + action;
    var t = showDesktopTargets(state);
    if (typeof t === "string") return t;
    if (!t.length)
        return "refused no-windows-to-minimize";
    return "taskbar-menu show-desktop"
        + " route=seat-show-desktop targets=["
        + t.join(",") + "]";
}

// Pinned / quick-launch truth (2026-12-24,
// plasma_shell mirror exact): guest pin records
// joined to the svc88 catalog, markers valid or
// nothing paints/routes, host never invents a
// pinned app, click = existing launch record,
// pin/unpin = intent record for guest kind 14/15.
function pinMarkersOk(state) {
    var ident = null, profile = null, i;
    for (i = 0; i < state.tray.length; i++) {
        if (state.tray[i].id === "tray:identity")
            ident = state.tray[i].title;
        if (state.tray[i].id === "tray:profile")
            profile = state.tray[i].title;
    }
    if (!ident || !profile) return false;
    var m = /^sid=(S-1-[0-9]+(-[0-9]+)+) session=([0-9]+)$/
        .exec(ident);
    if (!m || parseInt(m[3], 10) < 1
            || (m[3].length > 1 && m[3][0] === "0"))
        return false;
    return profile.length <= 128
        && profile.trim() === profile
        && profile.indexOf("|") < 0
        && !/[\x00-\x1f\x7f]/.test(profile);
}
function pinMarkerRefusal(state) {
    var hasIdent = false, hasProfile = false, i;
    for (i = 0; i < state.tray.length; i++) {
        if (state.tray[i].id === "tray:identity")
            hasIdent = true;
        if (state.tray[i].id === "tray:profile")
            hasProfile = true;
    }
    if (!hasIdent)
        return "refused missing-identity-marker";
    if (!hasProfile)
        return "refused missing-profile-marker";
    if (!pinMarkersOk(state))
        return "refused malformed-identity-marker";
    return null;
}
function pinCatalogApp(state, appId) {
    var apps = state.apps || [], i;
    for (i = 0; i < apps.length; i++)
        if (apps[i].id === appId) return apps[i];
    return null;
}
function pinnedButtons(state) {
    if (!pinMarkersOk(state)) return [];
    var running = {}, pressed = {}, out = [], i, w;
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.kind === "top") running[w.group] = true;
    }
    var buttons = taskButtons(state);
    for (i = 0; i < buttons.length; i++)
        if (buttons[i].pressed)
            pressed[buttons[i].group] = true;
    var pins = (state.pins || []).slice().sort(
        function (a, b) { return a.order - b.order; });
    for (i = 0; i < pins.length; i++) {
        var a = pinCatalogApp(state, pins[i].id);
        if (!a) continue;
        out.push({id: a.id, label: a.name,
                  icon_ref: a.icon,
                  icon: paintIcon(state, a.icon),
                  order: pins[i].order,
                  sides: a.sides,
                  preferred: a.preferred,
                  running: !!running[a.id],
                  pressed: !!pressed[a.id],
                  route_badge: routeBadge(state, a.id)
                      ? routeBadge(state, a.id).side : null,
                  route_mode: routeBadge(state, a.id)
                      ? routeBadge(state, a.id).mode : null,
                  route_pressed: !!routeBadge(state, a.id),
                  pinned: true});
    }
    return out;
}
function pinnedClickRoute(state, appId, side) {
    if (appId === "tray:start"
            || appId === "tray:identity"
            || appId === "tray:profile")
        return "refused marker-app " + appId;
    var refusal = pinMarkerRefusal(state);
    if (refusal) return refusal;
    var app = String(appId).toLowerCase(), i, isPinned = false;
    var pins = state.pins || [];
    for (i = 0; i < pins.length; i++)
        if (pins[i].id === app) isPinned = true;
    if (!isPinned)
        return "refused not-pinned " + appId;
    var a = pinCatalogApp(state, app);
    if (!a) return "refused stale-app " + appId;
    if (!side && routeBadge(state, a.id))
        return "launch " + a.id + " side="
            + routeBadge(state, a.id).side;
    if (!side) return "launch " + a.id;
    if (a.sides.indexOf(side) < 0)
        return "refused side-unavailable " + a.id
            + " " + side;
    return "launch " + a.id + " side=" + side;
}
function pinRoute(state, appId) {
    if (appId === "tray:start"
            || appId === "tray:identity"
            || appId === "tray:profile")
        return "refused marker-app " + appId;
    var refusal = pinMarkerRefusal(state);
    if (refusal) return refusal;
    var app = String(appId).toLowerCase();
    var a = pinCatalogApp(state, app);
    if (!a) return "refused stale-app " + appId;
    var pins = state.pins || [], i;
    for (i = 0; i < pins.length; i++)
        if (pins[i].id === app)
            return "refused already-pinned " + app;
    if (a.sides.indexOf("guest") < 0)
        return "refused side-unavailable " + app
            + " guest";
    if (!state.guestAwake)
        return "refused guest-asleep " + app
            + " power-on-available";
    return "pin " + app;
}
function unpinRoute(state, appId) {
    if (appId === "tray:start"
            || appId === "tray:identity"
            || appId === "tray:profile")
        return "refused marker-app " + appId;
    var refusal = pinMarkerRefusal(state);
    if (refusal) return refusal;
    var app = String(appId).toLowerCase();
    var pins = state.pins || [], i, isPinned = false;
    for (i = 0; i < pins.length; i++)
        if (pins[i].id === app) isPinned = true;
    if (!isPinned)
        return "refused not-pinned " + appId;
    if (!state.guestAwake)
        return "refused guest-asleep " + app
            + " power-on-available";
    return "unpin " + app;
}

// Alt-Tab switcher (2026-12-24, plasma_shell
// alt_tab/alt_tab_route mirror exact): current
// first (focused top or focused owned/popup's top
// owner), then writer-observed mru history, then
// never-observed top windows in state order
// (observed=false, history never invented).
// Minimized/flashing stay listed; owned/popup ride
// their owner. Route steps count Tab presses from
// current wrapping (no current: first Tab = most
// recent), tail is clickRoute(target) route exact,
// bad steps / <2 windows / wrap-to-current refuse.
function altTab(state) {
    var tops = [], by = {}, i, w;
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.kind === "top") { tops.push(w); by[w.id] = w; }
    }
    var current = null;
    for (i = 0; i < state.windows.length; i++) {
        w = state.windows[i];
        if (w.focused)
            current = w.kind === "top" ? w.id : w.owner;
    }
    var order = [], inOrder = {};
    if (current && by[current]) {
        order.push(current); inOrder[current] = true;
    }
    var mru = state.mru || [];
    for (i = 0; i < mru.length; i++)
        if (by[mru[i]] && !inOrder[mru[i]]) {
            order.push(mru[i]); inOrder[mru[i]] = true;
        }
    var observed = {};
    for (i = 0; i < order.length; i++) observed[order[i]] = true;
    for (i = 0; i < tops.length; i++)
        if (!inOrder[tops[i].id]) {
            order.push(tops[i].id);
            inOrder[tops[i].id] = true;
        }
    var out = [];
    for (i = 0; i < order.length; i++) {
        w = by[order[i]];
        var raw = w.icon && w.icon !== "-"
            ? w.icon : catalogIcon(state, w.group);
        out.push({id: w.id, label: w.title, group: w.group,
                  icon_ref: raw,
                  icon: paintIcon(state, raw),
                  side: w.side,
                  current: w.id === current,
                  observed: !!observed[w.id],
                  minimized: !!w.minimized,
                  fullscreen: !!w.fullscreen,
                  flashing: !!w.flashing});
    }
    return out;
}
function altTabRoute(state, steps) {
    if (steps === undefined) steps = 1;
    if (typeof steps !== "number"
            || Math.floor(steps) !== steps
            || steps < 1 || steps > 128)
        return "refused bad-alt-tab-steps " + steps;
    var entries = altTab(state);
    if (entries.length < 2)
        return "refused no-alt-tab-target";
    var hasCurrent = false, i;
    for (i = 0; i < entries.length; i++)
        if (entries[i].current) hasCurrent = true;
    var base = hasCurrent ? 0 : -1;
    var target = entries[(base + steps) % entries.length];
    if (target.current)
        return "refused alt-tab-current " + target.id;
    var route = clickRoute(state, target.id);
    if (route.indexOf("refused") === 0) return route;
    var tail = route.split(" ").slice(2).join(" ");
    return "alt-tab steps=" + steps + " target="
        + target.id + " " + tail;
}
