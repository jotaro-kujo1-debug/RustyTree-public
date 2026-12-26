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
    var seen = {}, seenApp = {}, pins = {};
    var recent = null, badges = {};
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
        } else if (p[0] === "app" && p.length === 10
                && (p[9] === "0" || p[9] === "1")
                && !seenApp[p[1]]) {
            seenApp[p[1]] = true;
            apps.push({id: p[1], name: p[2], icon: p[3],
                       sides: p[5].split("+"), preferred: p[6],
                       start: p[9] === "1"});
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
        } else if (p[0] === "recent") {
            // Start recent/frequent (2026-12-24,
            // plasma mirror): one line id:uses
            // most-recent-first, cap 16, uses
            // canonical 1..9999; bad/dup/second
            // skipped whole (recent=false), Start-
            // catalog check after the loop.
            if (recent !== null) recent = false;
            else {
                recent = [];
                if (p.length - 1 < 1
                        || p.length - 1 > 16)
                    recent = false;
                else for (var ri = 1; ri < p.length;
                        ri++) {
                    var rx = p[ri], rc = rx.lastIndexOf(":");
                    var rid = rc < 0 ? "" : rx.substring(0, rc);
                    var ruses = rc < 0 ? "" : rx.substring(rc + 1);
                    var rok = /^[a-z0-9][a-z0-9._-]*$/.test(rid)
                        && rid.length <= 64
                        && /^[0-9]+$/.test(ruses)
                        && !(ruses.length > 1
                             && ruses[0] === "0")
                        && parseInt(ruses, 10) >= 1
                        && parseInt(ruses, 10) <= 9999;
                    for (var rj = 0; rok
                            && rj < recent.length; rj++)
                        if (recent[rj].id === rid)
                            rok = false;
                    if (!rok) { recent = false; break; }
                    recent.push({id: rid,
                        uses: parseInt(ruses, 10)});
                }
            }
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
    var pinList = Object.keys(pins).map(function (id) {
        return {id: id, order: pins[id]};
    }).sort(function (a, b) { return a.order - b.order; });
    var recentList = [];
    if (recent) {
        var startIds = {};
        for (var ai = 0; ai < apps.length; ai++)
            if (apps[ai].start)
                startIds[apps[ai].id] = true;
        var recentOk = true;
        for (var rk = 0; rk < recent.length; rk++)
            if (!startIds[recent[rk].id])
                recentOk = false;
        if (recentOk) recentList = recent;
    }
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
            pins: pinList, recent: recentList,
            routeBadges: badgeList,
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
                  flashing: !!w.flashing,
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
    var recentBy = {};
    var recentList2 = state.recent || [];
    for (i = 0; i < recentList2.length; i++)
        recentBy[recentList2[i].id] =
            {uses: recentList2[i].uses, rank: i};
    var pinned = {};
    if (pinMarkersOk(state)) {
        var pinList = state.pins || [];
        for (i = 0; i < pinList.length; i++)
            pinned[pinList[i].id] = true;
    }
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
                    pressed: !!pressed[a.id],
                    pinned: !!pinned[a.id],
                    route_badge: routeBadge(state, a.id)
                        ? routeBadge(state, a.id).side
                        : null,
                    route_mode: routeBadge(state, a.id)
                        ? routeBadge(state, a.id).mode
                        : null,
                    route_pressed:
                        !!routeBadge(state, a.id),
                    uses: recentBy[a.id]
                        ? recentBy[a.id].uses : 0,
                    recent_rank: recentBy[a.id]
                        ? recentBy[a.id].rank : -1};
        });
}
function menuPinned(state) {
    // plasma_shell.start_pinned mirror: guest pin
    // order exact, Start entries only, pinned flag
    // marker-gated in menuEntries (no markers, no
    // section); non-Start pins stay taskbar-row only.
    var by = {}, entries = menuEntries(state), i;
    for (i = 0; i < entries.length; i++)
        by[entries[i].id] = entries[i];
    var out = [], list = state.pins || [];
    for (i = 0; i < list.length; i++)
        if (by[list[i].id] && by[list[i].id].pinned)
            out.push(by[list[i].id]);
    return out;
}
function menuRecent(state) {
    // plasma_shell.start_recent mirror: observed
    // entries, stored most-recent-first exact.
    var by = {}, entries = menuEntries(state), i;
    for (i = 0; i < entries.length; i++)
        by[entries[i].id] = entries[i];
    var out = [], list = state.recent || [];
    for (i = 0; i < list.length; i++)
        if (by[list[i].id]) out.push(by[list[i].id]);
    return out;
}
function menuFrequent(state) {
    // plasma_shell.start_frequent mirror: uses
    // descending, ties keep recent order (rank).
    return menuRecent(state).slice().sort(
        function (a, b) {
            return b.uses - a.uses
                || a.recent_rank - b.recent_rank;
        });
}
function searchTokens(query) {
    // plasma_shell._search_tokens mirror: null = bad
    // query (not string, over 64, '|' or control).
    if (typeof query !== "string" || query.length > 64)
        return null;
    for (var i = 0; i < query.length; i++) {
        var c = query.charCodeAt(i);
        if (query[i] === "|" || c < 32 || c === 127)
            return null;
    }
    var t = query.toLowerCase().split(/\s+/);
    return t.filter(function (x) { return x !== ""; });
}
function menuSearch(state, query) {
    // plasma_shell.start_search mirror exact: filters
    // the same start=1 catalog menuEntries paints,
    // every token substring-matches label or id,
    // ranking exact / prefix / word-prefix /
    // substring, ties keep name order. Empty query =
    // menuEntries exact, bad query refusal string,
    // no match = empty list.
    var tokens = searchTokens(query);
    if (tokens === null)
        return "refused bad-search-query";
    var entries = menuEntries(state);
    if (tokens.length === 0) return entries;
    var q = tokens.join(" "), ranked = [], i, j;
    for (i = 0; i < entries.length; i++) {
        var e = entries[i];
        var label = e.label.toLowerCase();
        var appId = e.id.toLowerCase();
        var ok = true;
        for (j = 0; j < tokens.length; j++)
            if (label.indexOf(tokens[j]) < 0
                    && appId.indexOf(tokens[j]) < 0)
                ok = false;
        if (!ok) continue;
        var score;
        if (q === label || q === appId) score = 0;
        else if (label.indexOf(q) === 0
                || appId.indexOf(q) === 0) score = 1;
        else {
            var words = label.split(/[\s\-_.]+/)
                .concat(appId.split(/[\s\-_.]+/));
            score = 3;
            for (j = 0; j < words.length; j++)
                if (words[j].indexOf(q) === 0) score = 2;
        }
        ranked.push({score: score, idx: i, entry: e});
    }
    ranked.sort(function (a, b) {
        return a.score - b.score || a.idx - b.idx;
    });
    return ranked.map(function (r) { return r.entry; });
}
function menuAllPrograms(state, expanded, query) {
    // plasma_shell.start_all_programs mirror exact:
    // collapsed paints no catalog rows, expanded
    // paints menuEntries exact, a search query
    // overrides collapse via menuSearch; expanded is
    // widget-local paint, never a seat record;
    // non-bool expanded / bad query refuse whole.
    if (typeof expanded !== "boolean")
        return "refused bad-all-programs";
    var tokens = searchTokens(query);
    if (tokens === null)
        return "refused bad-search-query";
    var catalog = menuEntries(state);
    var entries;
    if (tokens.length !== 0)
        entries = menuSearch(state, query);
    else if (expanded)
        entries = catalog;
    else
        entries = [];
    return {label: "All Programs", expanded: expanded,
            count: catalog.length, entries: entries};
}
function menuSearchNav(state, query, index, delta) {
    // plasma_shell.start_search_nav mirror exact:
    // Up/Down wrap over the menuSearch hits, stale
    // index recovers to the nearest end, bad query /
    // empty / no hits / bad index-or-delta refuse
    // whole. Returns new index or refusal string.
    var tokens = searchTokens(query);
    if (tokens === null)
        return "refused bad-search-query";
    if (typeof index !== "number"
            || Math.floor(index) !== index
            || typeof delta !== "number"
            || (delta !== 1 && delta !== -1))
        return "refused bad-search-nav";
    if (tokens.length === 0)
        return "refused no-search-match";
    var hits = menuSearch(state, query);
    if (hits.length === 0)
        return "refused no-search-match";
    if (index < 0 || index >= hits.length)
        return delta === 1 ? 0 : hits.length - 1;
    return (index + delta + hits.length) % hits.length;
}
function menuSearchRoute(state, query, index) {
    // plasma_shell.start_search_route mirror: Enter
    // launches the selected match (index omitted/0 =
    // top match, pre-nav behavior exact) via
    // menuClickRoute; empty/no match refuses
    // no-search-match, bad query refuses
    // bad-search-query, bad index refuses
    // bad-search-index whole, never clamped.
    var tokens = searchTokens(query);
    if (tokens === null)
        return "refused bad-search-query";
    if (tokens.length === 0)
        return "refused no-search-match";
    var hits = menuSearch(state, query);
    if (hits.length === 0)
        return "refused no-search-match";
    if (index === undefined) index = 0;
    if (typeof index !== "number"
            || Math.floor(index) !== index
            || index < 0 || index >= hits.length)
        return "refused bad-search-index";
    return menuClickRoute(state, hits[index].id, null);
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
    if (!side && e.route_badge)
        return "launch " + e.id + " side=" + e.route_badge;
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
    var pinAction = e.pinned ? "unpin" : "pin";
    return [
        {action: "host", label: "Open here",
         enabled: e.sides.indexOf("host") >= 0},
        {action: "guest", label: "Open in guest",
         enabled: e.sides.indexOf("guest") >= 0
             && !!state.guestAwake},
        {action: pinAction,
         label: pinAction === "unpin"
             ? "Unpin from taskbar" : "Pin to taskbar",
         enabled: e.sides.indexOf("guest") >= 0
             && !!state.guestAwake
             && pinMarkersOk(state)}];
}
function menuContextRoute(state, appId, action) {
    // plasma_shell.menu_context_route mirror: explicit
    // side always carried, bad action / asleep guest
    // refuse exact, claim never trusted.
    if (action === "pin") return pinRoute(state, appId);
    if (action === "unpin")
        return unpinRoute(state, appId);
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
