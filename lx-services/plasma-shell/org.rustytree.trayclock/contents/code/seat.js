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
// Px (2026-12-24 tray icon pixels): trailing
// px:<-|16:<2048 lower hex>> after icon, real guest
// 16x16 BGRA (plasma_shell mirror; bad/marker/
// misplaced skipped whole, absent re-add keeps,
// px:- clears to "-"); main + overflow models carry
// px + icon_px PNG data URI (trayPxDataUri, byte-
// exact plasma paint_px), QML paints pixels ahead
// of catalog icon-ref, "-" = catalog fallback.
// Tooltip (2026-12-24): trailing tooltip:<text|-> after
// px, real szTip hover text (plasma_shell mirror;
// bad/marker/misplaced skipped whole, absent re-add
// keeps, tooltip:- clears to "-"); main + overflow
// models carry tooltip for QML ToolTip, trayTooltip
// refuses marker/stale exact, "-" = no hover text.
// Clock/calendar (2026-12-24): host clock truth, click
// toggles host Olive calendar popup, clockClick sink
// record exact (plasma_shell clock_route mirror, no
// guest intent), calendarModel Sunday-first 6x7 grid
// mirror, bad date refused whole.
// Toast click-through (2026-12-24): toast-add/
// toast-remove seat truth paints the stack above
// the tray (plasma_shell mirror; bad/over-cap/
// owner-not-top skipped whole, re-add updates in
// place); click raises the owner raise-only
// (focused never toggle-minimizes, modal takes
// it, minimized restores) and dismisses, close
// dismisses without raising.
// Clock right-click (2026-12-24): classic taskbar
// context menu host truth, clockMenu entries +
// clockContext/clockMenuRoute sink records exact
// (plasma_shell mirror, no guest intent), marker/
// bad action refused whole.
function parseState(text) {
    var wins = [], tray = [], apps = [], toasts = [], guestAwake = false, seen = {}, seenApp = {};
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
                       icon: p.length >= 13 && p[12] !== "-"
                           ? p[12] : "-",
                       flashing: p.length >= 15
                           && p[14] === "flash:1",
                       fullscreen: p.length === 16
                           && p[15] === "fs:1",
                       tooltip: wtt,
                       side: p[1].indexOf("linux:") === 0 ? "linux" : "guest"});
        } else if (p[0] === "tray-add"
                && (p.length === 3 || p.length === 4
                    || p.length === 5
                    || p.length === 6
                    || p.length === 7)) {
            var tooltip = null, badTooltip = false;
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
                    badTooltip = true;
                else tooltip = tr;
                p = p.slice(0, p.length - 1);
            } else {
                for (var tk = 3; tk < p.length; tk++)
                    if (p[tk].indexOf("tooltip:") === 0)
                        badTooltip = true;
            }
            var px = null, badPx = false;
            if (p[p.length - 1].indexOf("px:") === 0) {
                var pr = p[p.length - 1].substring(3);
                if ((p.length - 1 !== 3 && p.length - 1 !== 4
                        && p.length - 1 !== 5)
                        || p[1] === "tray:start"
                        || p[1] === "tray:identity"
                        || p[1] === "tray:profile"
                        || (pr !== "-"
                            && !/^16:[0-9a-f]{2048}$/.test(pr)))
                    badPx = true;
                else px = pr;
                p = p.slice(0, p.length - 1);
            } else {
                for (var pk = 3; pk < p.length; pk++)
                    if (p[pk].indexOf("px:") === 0)
                        badPx = true;
            }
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
            if (!badTooltip && !badPx && !badIcon && (base === 3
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
                    if (px !== null) found.px = px;
                    if (tooltip !== null)
                        found.tooltip = tooltip;
                } else tray.push({id: p[1], title: p[2],
                    hidden: base === 4
                        && p[3] === "hidden:1",
                    icon: icon !== null ? icon : "-",
                    px: px !== null ? px : "-",
                    tooltip: tooltip !== null
                        ? tooltip : "-"});
            }
        } else if (p[0] === "tray-remove" && p.length >= 2) {
            tray = tray.filter(function (t) {
                return t.id !== p[1];
            });
        } else if (p[0] === "toast-add" && p.length === 4
                && p[1].length <= 64
                && /^toast:[a-z0-9][a-z0-9._-]*$/.test(p[1])
                && (p[2].indexOf("linux:") === 0
                    || p[2].indexOf("hwnd:") === 0)
                && p[2].length <= 64
                && p[3] && p[3].length <= 128
                && p[3].trim() === p[3]
                && !/[\x00-\x1f]/.test(p[3])) {
            var tfound = null;
            for (var tj = 0; tj < toasts.length; tj++)
                if (toasts[tj].id === p[1])
                    tfound = toasts[tj];
            if (tfound) {
                tfound.owner = p[2]; tfound.title = p[3];
            } else if (toasts.length < 8)
                toasts.push({id: p[1], owner: p[2],
                             title: p[3]});
        } else if (p[0] === "toast-remove"
                && p.length === 2) {
            toasts = toasts.filter(function (t) {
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
    return {windows: wins, tray: tray, apps: apps, toasts: toasts, guestAwake: guestAwake};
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
function trayPxDataUri(px) {
    // plasma_shell.paint_px mirror: 16x16 BGRA hex ->
    // RGBA PNG data URI, stored zlib block, bytes
    // exact; invalid/absent -> "-" (catalog fallback,
    // malformed/marker pixels never paint).
    if (!px || !/^16:[0-9a-f]{2048}$/.test(px))
        return "-";
    var raw = [], y, x, i;
    for (y = 0; y < 16; y++) {
        raw.push(0);
        for (x = 0; x < 16; x++) {
            i = 3 + (y * 64 + x * 4) * 2;
            var b = parseInt(px.substr(i, 2), 16),
                g = parseInt(px.substr(i + 2, 2), 16),
                r = parseInt(px.substr(i + 4, 2), 16),
                a = parseInt(px.substr(i + 6, 2), 16);
            raw.push(r, g, b, a);
        }
    }
    var crcTable = [];
    for (i = 0; i < 256; i++) {
        var c = i;
        for (var k = 0; k < 8; k++)
            c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        crcTable.push(c >>> 0);
    }
    function crc32(bytes) {
        var c = 0xffffffff;
        for (var j = 0; j < bytes.length; j++)
            c = crcTable[(c ^ bytes[j]) & 255]
                ^ (c >>> 8);
        return (c ^ 0xffffffff) >>> 0;
    }
    function u32be(v) {
        return [(v >>> 24) & 255, (v >>> 16) & 255,
                (v >>> 8) & 255, v & 255];
    }
    function chunk(tag, data) {
        var body = tag.concat(data);
        return u32be(data.length).concat(body)
            .concat(u32be(crc32(body)));
    }
    var adlerA = 1, adlerB = 0;
    for (i = 0; i < raw.length; i++) {
        adlerA = (adlerA + raw[i]) % 65521;
        adlerB = (adlerB + adlerA) % 65521;
    }
    var n = raw.length;
    var idat = [0x78, 0x01, 0x01, n & 255, (n >>> 8) & 255,
                (~n) & 255, ((~n) >>> 8) & 255]
        .concat(raw)
        .concat(u32be(((adlerB << 16) | adlerA) >>> 0));
    var ihdr = [0, 0, 0, 16, 0, 0, 0, 16, 8, 6, 0, 0, 0];
    var png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a,
               0x1a, 0x0a]
        .concat(chunk([0x49, 0x48, 0x44, 0x52], ihdr))
        .concat(chunk([0x49, 0x44, 0x41, 0x54], idat))
        .concat(chunk([0x49, 0x45, 0x4e, 0x44], []));
    var b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
        + "abcdefghijklmnopqrstuvwxyz0123456789+/";
    var out = "";
    for (i = 0; i < png.length; i += 3) {
        var v = (png[i] << 16)
            | ((png[i + 1] || 0) << 8) | (png[i + 2] || 0);
        out += b64[(v >>> 18) & 63] + b64[(v >>> 12) & 63]
            + (i + 1 < png.length
                ? b64[(v >>> 6) & 63] : "=")
            + (i + 2 < png.length ? b64[v & 63] : "=");
    }
    return "data:image/png;base64," + out;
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
                icon: paintIcon(state, t.icon || "-"),
                px: t.px || "-",
                icon_px: trayPxDataUri(t.px || "-"),
                tooltip: t.tooltip || "-"};
    });
}
function trayTooltip(state, trayId) {
    // plasma_shell.tray_tooltip mirror: real szTip
    // text or "-", markers incl. tray:start and
    // stale/removed refuse whole, no hover shown.
    if (trayId === "tray:identity"
            || trayId === "tray:profile"
            || trayId === "tray:start")
        return "refused marker-tray " + trayId;
    for (var i = 0; i < state.tray.length; i++)
        if (state.tray[i].id === trayId)
            return state.tray[i].tooltip || "-";
    return "refused stale-tray " + trayId;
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
                icon: paintIcon(state, t.icon || "-"),
                px: t.px || "-",
                icon_px: trayPxDataUri(t.px || "-"),
                tooltip: t.tooltip || "-"};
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
function toastButtons(state) {
    // plasma_shell.toast_buttons mirror: seat toast
    // order, owner must be a painted top window
    // (stale/non-top owner never paints).
    var out = [];
    var list = state.toasts || [];
    for (var i = 0; i < list.length; i++) {
        var w = winById(state, list[i].owner);
        if (!w || w.kind !== "top") continue;
        out.push({id: list[i].id, owner: list[i].owner,
                  title: list[i].title,
                  side: list[i].owner.indexOf("linux:") === 0
                      ? "linux" : "guest",
                  owner_title: w.title,
                  owner_group: w.group});
    }
    return out;
}
function toastClick(state, toastId) {
    // plasma_shell.toast_click_route mirror:
    // raise-only, focused owner never minimizes.
    var list = state.toasts || [], t = null, i;
    for (i = 0; i < list.length; i++)
        if (list[i].id === toastId) t = list[i];
    if (!t) return "refused stale-toast " + toastId;
    if (!winById(state, t.owner))
        return "refused stale-window " + t.owner;
    if (t.owner.indexOf("linux:") === 0)
        return "toast-click|" + toastId + " owner="
            + t.owner + " route=kwin-raise";
    var target = modalTarget(state, t.owner);
    if (target === null) return "refused modal-cycle";
    var restore = restoreChain(state, target);
    var suffix = restore.length
        ? " restore=[" + restore.join(",") + "]" : "";
    return target !== t.owner
        ? "toast-click|" + toastId + " owner=" + t.owner
            + " route=guest-focus-modal modal=" + target
            + suffix
        : "toast-click|" + toastId + " owner=" + t.owner
            + " route=guest-focus" + suffix;
}
function toastDismiss(state, toastId) {
    // plasma_shell.toast_dismiss_route mirror.
    var list = state.toasts || [];
    for (var i = 0; i < list.length; i++)
        if (list[i].id === toastId)
            return "toast-dismiss|" + toastId
                + " route=seat-toast";
    return "refused stale-toast " + toastId;
}
function startRoute(state) {
    return state.guestAwake
        ? "start route=host-menu+guest-intent tray-click|tray:start"
        : "start route=host-menu guest-asleep power-on-available";
}
function clockClick(state, expanded) {
    // plasma_shell.clock_route mirror: host calendar
    // flyout toggle, guest awake/asleep changes
    // nothing, no guest intent queued.
    return "clock-click route=host-calendar open="
        + (expanded ? "1" : "0");
}
function clockButton(state, expanded) {
    // plasma_shell.clock_button mirror: pressed =
    // calendar popup open (widget-local truth).
    return {label: "clock", pressed: !!expanded,
            guest_awake: !!state.guestAwake,
            route: clockClick(state, expanded)};
}
function clockMenu(state) {
    // plasma_shell.clock_menu mirror: Adjust
    // date/time + Taskbar settings, both host truth,
    // enabled guest awake or asleep.
    return [
        {action: "adjust-date-time",
         label: "Adjust date/time...", enabled: true},
        {action: "taskbar-settings",
         label: "Taskbar settings", enabled: true}];
}
function clockContext(state, expanded) {
    // plasma_shell.clock_context_route mirror.
    return "clock-context route=host-taskbar-menu open="
        + (expanded ? "1" : "0");
}
function clockMenuRoute(state, action) {
    // plasma_shell.clock_menu_route mirror: marker/
    // bad action refuse whole, host routes only.
    if (action === "tray:start"
            || action === "tray:identity"
            || action === "tray:profile")
        return "refused marker-clock " + action;
    if (action === "adjust-date-time")
        return "clock-menu adjust-date-time"
            + " route=host-datetime";
    if (action === "taskbar-settings")
        return "clock-menu taskbar-settings"
            + " route=host-taskbar-settings";
    return "refused bad-clock-action " + action;
}
function calendarModel(year, month,
        todayYear, todayMonth, todayDay) {
    // plasma_shell.calendar_model mirror: Sunday-first
    // 42-cell grid, adjacent-month in_month false,
    // today exact only, bad date refused whole.
    function isInt(v) {
        return typeof v === "number" && isFinite(v)
            && Math.floor(v) === v;
    }
    if (!isInt(year) || !isInt(month)
            || year < 1900 || year > 2100
            || month < 1 || month > 12)
        return "refused bad-calendar-date";
    var hasToday = todayYear !== undefined
        && todayYear !== null && todayYear !== 0;
    if (hasToday) {
        if (!isInt(todayYear) || !isInt(todayMonth)
                || !isInt(todayDay)
                || todayYear < 1900 || todayYear > 2100)
            return "refused bad-calendar-date";
        var td = new Date(Date.UTC(todayYear,
            todayMonth - 1, todayDay));
        if (td.getUTCFullYear() !== todayYear
                || td.getUTCMonth() !== todayMonth - 1
                || td.getUTCDate() !== todayDay)
            return "refused bad-calendar-date";
    }
    var months = ["January", "February", "March",
        "April", "May", "June", "July", "August",
        "September", "October", "November",
        "December"];
    var first = new Date(Date.UTC(year, month - 1, 1));
    var start = Date.UTC(year, month - 1,
        1 - first.getUTCDay());
    var cells = [];
    for (var i = 0; i < 42; i++) {
        var d = new Date(start + i * 86400000);
        cells.push({day: d.getUTCDate(),
            in_month: d.getUTCMonth() === month - 1,
            today: hasToday
                && d.getUTCFullYear() === todayYear
                && d.getUTCMonth() === todayMonth - 1
                && d.getUTCDate() === todayDay});
    }
    return {year: year, month: month,
            month_name: months[month - 1],
            weekdays: ["Su", "Mo", "Tu", "We", "Th",
                       "Fr", "Sa"],
            cells: cells};
}
