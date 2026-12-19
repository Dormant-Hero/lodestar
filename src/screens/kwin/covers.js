// The covers' rules, added to the session script when Lodestar blacks out screens
// (screens/kwin.rs `cover_rules`, which puts the values before it: coverTitle, staleAfter).
// The heartbeat's ticks since Lodestar last renamed a cover: counted, not measured with the
// clock, so a clock set back doesn't hide a stall and a suspend doesn't look like one.
let quiet = 0;
let stale = false;
let waiting = false;
function isCover(w) {
    return w.pid === me && w.caption.startsWith(coverTitle);
}
function sameScreen(a, b) {
    return a.output !== null && b.output !== null && a.output.name === b.output.name;
}
function shown(w) {
    return !w.deleted && w.normalWindow && !w.minimized;
}
function gameShown() {
    return workspace.windowList().some(function (g) {
        return shown(g) && isGame(g);
    });
}
let gameSeen = gameShown();
function gameOn(c) {
    for (const g of workspace.windowList()) {
        if (shown(g) && sameScreen(g, c) && isGame(g)) {
            return true;
        }
    }
    return false;
}
// A cover shown again goes in front of the windows raised on its screen meanwhile.
function raise(w) {
    if (typeof workspace.raiseWindow === "function") {
        workspace.raiseWindow(w);
    }
}
function coverRules() {
    const a = workspace.activeWindow;
    const front = a === null ? false : a.pid === me || verdict(a);
    waiting = front === null && !stale;
    if (waiting) {
        // Lodestar is being asked about the window in front: the answer looks again, or the
        // heartbeat once no answer came in time. The cover on its screen goes now (it is above
        // ordinary windows, so it would hide the one just brought forward).
        for (const w of workspace.windowList()) {
            if (isCover(w) && a !== w && sameScreen(a, w) && !w.minimized) {
                w.minimized = true;
            }
        }
        return;
    }
    const playing = gameShown();
    gameSeen = gameSeen || playing;
    const keep = !stale && !(gameSeen && !playing) && front === true;
    for (const w of workspace.windowList()) {
        if (!isCover(w)) {
            continue;
        }
        w.skipTaskbar = true;
        w.skipSwitcher = true;
        w.skipPager = true;
        // KWin keeps only the active window's fullscreen in front: an inactive cover is an
        // ordinary window, and a browser or chat raised on its screen would show over the black.
        // It is hidden whenever another program is in front, so above them is safe.
        if (!w.keepAbove) {
            w.keepAbove = true;
        }
        const hide = !keep || (a !== w && sameScreen(a, w)) || gameOn(w);
        if (w.minimized !== hide) {
            w.minimized = hide;
            if (!hide) {
                raise(w);
            }
        }
    }
}
let last = workspace.activeWindow !== null && !isCover(workspace.activeWindow) ? workspace.activeWindow : null;
function candidates() {
    const list = workspace.windowList();
    const out = [];
    if (last !== null && list.includes(last) && shown(last)) {
        out.push(last);
    }
    for (const w of list) {
        if (shown(w) && isGame(w) && !out.includes(w)) {
            out.push(w);
        }
    }
    for (const w of list) {
        if (w.pid === me && !isCover(w) && shown(w) && !out.includes(w)) {
            out.push(w);
        }
    }
    return out;
}
let bouncing = false;
function onActivated() {
    const a = workspace.activeWindow;
    if (a !== null && isCover(a)) {
        if (!bouncing) {
            bouncing = true;
            for (const b of candidates()) {
                workspace.activeWindow = b;
                if (workspace.activeWindow === b) {
                    break;
                }
            }
            bouncing = false;
            if (workspace.activeWindow !== a) {
                return;
            }
        }
    } else if (a !== null) {
        last = a;
    }
    coverRules();
}
function onRemoved(w) {
    if (w === last) {
        last = null;
    }
    adopted.delete(w);
    coverRules();
}
function beat() {
    quiet = 0;
    if (stale) {
        stale = false;
        coverRules();
    }
}
// The game's windows moving to another screen or being minimised look again.
const adopted = new Set();
function watch(w) {
    if (isCover(w)) {
        w.captionChanged.connect(beat);
        w.outputChanged.connect(coverRules);
        beat();
    } else if (!adopted.has(w) && w.normalWindow && isGame(w)) {
        adopted.add(w);
        w.outputChanged.connect(coverRules);
        w.minimizedChanged.connect(coverRules);
    }
}
for (const w of workspace.windowList()) {
    watch(w);
}
answerHooks.push(function () {
    for (const w of workspace.windowList()) {
        if (!isCover(w)) {
            watch(w);
        }
    }
    coverRules();
});
workspace.windowActivated.connect(onActivated);
workspace.windowAdded.connect(watch);
workspace.windowAdded.connect(coverRules);
workspace.windowRemoved.connect(onRemoved);
const heartbeat = new QTimer();
heartbeat.interval = 1000;
heartbeat.timeout.connect(function () {
    if (waiting) {
        coverRules();
    }
    quiet += 1;
    if (!stale && quiet * heartbeat.interval > staleAfter && workspace.windowList().some(isCover)) {
        stale = true;
        coverRules();
    }
});
heartbeat.start();
coverRules();
