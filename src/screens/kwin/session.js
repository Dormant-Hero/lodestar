// Lodestar's session script for KWin 6 (screens/kwin.rs `session_script`, which puts the values
// before it: me, gamePids, newPids, gameClass, target, settleMs, settleTries). It sends the running
// game's new windows to the game's screen.
function isGame(w) {
    return w.pid !== me && (gamePids.includes(w.pid) || (gameClass !== "" && w.resourceClass === gameClass));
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
const settling = new Map();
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
        send(w);
    }
}
function place(w) {
    if (target === "" || !w.normalWindow || !isGame(w)) {
        return;
    }
    send(w);
    if (!settling.has(w)) {
        settling.set(w, { at: Date.now(), tries: 0 });
        w.outputChanged.connect(function () {
            settle(w);
        });
    }
}
workspace.windowAdded.connect(place);
workspace.windowRemoved.connect(function (w) {
    settling.delete(w);
});
for (const w of workspace.windowList()) {
    if (newPids.includes(w.pid)) {
        place(w);
    }
}
