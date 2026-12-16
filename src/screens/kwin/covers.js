// The covers' rules, added to the session script when Lodestar blacks out screens
// (screens/kwin.rs `cover_rules`, which puts the values before it: coverTitle, staleAfter).
let lastBeat = Date.now();
let stale = false;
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
        return isGame(g) && shown(g);
    });
}
let gameSeen = gameShown();
function gameOn(c) {
    for (const g of workspace.windowList()) {
        if (isGame(g) && shown(g) && sameScreen(g, c)) {
            return true;
        }
    }
    return false;
}
function coverRules() {
    const a = workspace.activeWindow;
    const playing = gameShown();
    gameSeen = gameSeen || playing;
    const keep = !stale && !(gameSeen && !playing) && a !== null && (a.pid === me || isGame(a));
    for (const w of workspace.windowList()) {
        if (!isCover(w)) {
            continue;
        }
        w.skipTaskbar = true;
        w.skipSwitcher = true;
        w.skipPager = true;
        const hide = !keep || (a !== w && sameScreen(a, w)) || gameOn(w);
        if (w.minimized !== hide) {
            w.minimized = hide;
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
        if (isGame(w) && shown(w) && !out.includes(w)) {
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
    coverRules();
}
function beat() {
    lastBeat = Date.now();
    if (stale) {
        stale = false;
        coverRules();
    }
}
function watch(w) {
    if (isCover(w)) {
        w.captionChanged.connect(beat);
        w.outputChanged.connect(coverRules);
        beat();
    } else if (isGame(w)) {
        w.outputChanged.connect(coverRules);
        w.minimizedChanged.connect(coverRules);
    }
}
for (const w of workspace.windowList()) {
    watch(w);
}
workspace.windowActivated.connect(onActivated);
workspace.windowAdded.connect(watch);
workspace.windowAdded.connect(coverRules);
workspace.windowRemoved.connect(onRemoved);
const heartbeat = new QTimer();
heartbeat.interval = 1000;
heartbeat.timeout.connect(function () {
    if (!stale && Date.now() - lastBeat > staleAfter && workspace.windowList().some(isCover)) {
        stale = true;
        coverRules();
    }
});
heartbeat.start();
coverRules();
