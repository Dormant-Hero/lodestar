// Lodestar's session script for KWin 6 (screens/kwin.rs `session_script`, which puts the values
// before it: me, gameClass, target, feed, feedPath, feedIface, knownPids, placeExisting, settled,
// settleMs, settleTries, askFor). It stays loaded while the game runs and sends the game's new
// windows to the game's screen.
//
// Which windows are the game's: Steam's class for the game at once, else Lodestar answers over
// D-Bus (`IsGame`, screens/feed.rs) for each process the first time one of its windows is seen.
// Until the answer comes (`askFor` at most), such a window is neither the game's nor not.
const verdicts = new Map();
const asked = new Map();
for (const pid of knownPids) {
    verdicts.set(pid, true);
}
const answerHooks = [];
function verdict(w) {
    if (w.pid === me) {
        return false;
    }
    if (gameClass !== "" && w.resourceClass === gameClass) {
        return true;
    }
    if (feed === "") {
        return false;
    }
    const v = verdicts.get(w.pid);
    if (v !== undefined) {
        return v;
    }
    const since = asked.get(w.pid);
    if (since === undefined) {
        const pid = w.pid;
        asked.set(pid, Date.now());
        callDBus(feed, feedPath, feedIface, "IsGame", String(pid), function (yes) {
            answered(pid, yes === true);
        });
        return null;
    }
    if (Date.now() - since > askFor) {
        answered(w.pid, false);
        return false;
    }
    return null;
}
function isGame(w) {
    return verdict(w) === true;
}
function answered(pid, yes) {
    if (verdicts.has(pid)) {
        return;
    }
    verdicts.set(pid, yes);
    for (const w of workspace.windowList()) {
        if (w.pid === pid) {
            place(w);
        }
    }
    for (const f of answerHooks) {
        f();
    }
}
function screenNamed(name) {
    for (const o of workspace.screens) {
        if (o.name === name) {
            return o;
        }
    }
    return null;
}
function send(w) {
    const o = screenNamed(target);
    if (o !== null && (w.output === null || w.output.name !== target)) {
        workspace.sendClientToScreen(w, o);
    }
}
// A game window placed is held to the screen for a while (settleMs, settleTries sends at most).
// Lodestar is told (`Settling`), so a script loaded after this one keeps holding it (`settled`).
const settling = new Map();
function report(w, tries) {
    if (feed !== "") {
        callDBus(feed, feedPath, feedIface, "Settling", String(w.internalId), String(tries));
    }
}
function settle(w) {
    const s = settling.get(w);
    if (s === undefined) {
        return;
    }
    if (Date.now() - s.at > settleMs || s.tries >= settleTries) {
        settling.delete(w);
        return;
    }
    if (w.output !== null && w.output.name !== target) {
        s.tries += 1;
        report(w, s.tries);
        send(w);
    }
}
function hold(w, at, tries) {
    if (settling.has(w)) {
        return;
    }
    settling.set(w, { at: at, tries: tries });
    w.outputChanged.connect(function () {
        settle(w);
    });
}
// The game's own windows, its splash screen and its dialogs that belong to no other window (a
// launcher's profile picker); not its menus, tooltips or a dialog on top of its window.
function placeable(w) {
    return w.normalWindow || w.splash || ((w.dialog || w.utility) && !w.transient);
}
// Windows not placed yet: those KWin adds from now on, and at the game's first load those
// already there (a window the player moved isn't moved back when the script is loaded again).
const fresh = new Set();
function place(w) {
    if (!fresh.has(w)) {
        return;
    }
    if (target === "" || !placeable(w)) {
        fresh.delete(w);
        return;
    }
    const v = verdict(w);
    if (v === null) {
        return;
    }
    fresh.delete(w);
    if (!v) {
        return;
    }
    send(w);
    hold(w, Date.now(), 0);
    report(w, 0);
}
for (const w of workspace.windowList()) {
    const was = settled[String(w.internalId)];
    if (was !== undefined) {
        hold(w, Date.now() - (settleMs - was[0]), was[1]);
    }
    if (placeExisting) {
        fresh.add(w);
    }
}
workspace.windowAdded.connect(function (w) {
    fresh.add(w);
    place(w);
});
workspace.windowRemoved.connect(function (w) {
    settling.delete(w);
    fresh.delete(w);
});
for (const w of workspace.windowList()) {
    place(w);
}
