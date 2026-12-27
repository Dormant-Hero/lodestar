// Lodestar's script for KWin while a Steam game starts (launch/steam/quiet.rs, which puts the
// values before it: scriptName, launchingTitles, mainTitles, feed, feedPath, feedIface, waitFor,
// lateFor, soonFor, deadAfter). It minimises Steam's harmless windows as KWin adds them, before
// their first picture: asking Lodestar first would show them for a quarter of a second. So Lodestar
// says beforehand what is harmless: `Next` answers when that changes ("<number> <letters>",
// `Harmless::letters` in windows.rs, whose rules these are; "x": the end, `Back` in quiet.rs).
let number = "";
let letters = "lw";
let off = false;
// When Steam's logs first and last said that it begins with the shaders.
let mainSince = 0;
let mainSaid = 0;
let heard = Date.now();
const known = new Map();

function has(letter) {
    return letters.indexOf(letter) >= 0;
}
function isSteams(w) {
    const c = String(w.resourceClass).toLowerCase();
    return (c === "steam" || c === "steamwebhelper") && w.normalWindow && !w.transient;
}
function kindOf(w) {
    // KWin adds " <2>" to a second window's title.
    const t = String(w.caption).replace(/ <\d+>\u200e?$/, "");
    return launchingTitles.includes(t) ? "launching" : mainTitles.includes(t) ? "main" : "other";
}
// Steam itself showed its main window at `at`, for the shaders: right as its logs say so.
function forShaders(at) {
    const near = (said) => at >= said - waitFor && at <= said + soonFor;
    return near(mainSince) || near(mainSaid);
}
// Steam's interface said that it begins with the shaders, its log not yet: a main window that
// opens later than `soonFor` after the first may still be shown for them.
function logToCome() {
    return has("m") && !has("s");
}
// A window that came back up just now was brought up by Steam: right after it opened (nobody clicks
// that fast), or for the shaders. Steam may do so more than once.
function bySteam(w, s) {
    const now = Date.now();
    return now <= s.at + soonFor || (kindOf(w) === "main" && has("m") && forShaders(now));
}
function harmless(kind) {
    return kind === "launching" ? has("l") : kind === "main" && (has("m") || has("u"));
}
// One line in Lodestar's log for each decision: which kind of window, never its title.
const names = { launching: "the Launching window", main: "Steam's main window", other: "another window of Steam's" };
function note(w, s, what) {
    const line = names[kindOf(w)] + " " + what;
    if (s.noted !== line) {
        s.noted = line;
        callDBus(feed, feedPath, feedIface, "Note", line);
    }
}
function age(at) {
    return at > 0 ? Date.now() - at + " ms" : "long";
}
function why(w) {
    return kindOf(w) === "launching" ? "" : has("u") ? " (Steam updates itself)" : " (the game's shaders)";
}
function tell(method, w) {
    callDBus(feed, feedPath, feedIface, method, String(w.internalId));
}
const timers = new Set();
function after(ms, f) {
    const t = new QTimer();
    timers.add(t);
    t.interval = ms;
    t.singleShot = true;
    t.timeout.connect(function () {
        timers.delete(t);
        f();
    });
    t.start();
}
function minimise(w, s) {
    s.self = true;
    w.minimized = true;
    s.self = false;
}
function hide(w, s) {
    note(w, s, (s.at > 0 && !s.shown ? "hidden, " : "hidden again, ") + age(s.at) + " after it opened" + why(w));
    s.shown = true;
    s.ours = has("u") ? "update" : "yes";
    s.held = s.raised = false;
    s.front = s.front || workspace.activeWindow === w;
    minimise(w, s);
    tell("Hid", w);
}
// Steam's log may be about to say what this main window is for: held back for a moment. One that
// came back up (`raised`) and isn't Steam's doing is the player's.
function hold(w, s, raised) {
    s.held = true;
    s.heldAt = Date.now();
    s.raised = raised;
    s.front = s.front || raised || workspace.activeWindow === w;
    minimise(w, s);
    tell("Hid", w);
    after(waitFor, function () {
        if (!s.held || !known.has(w)) {
            return;
        }
        if (s.raised && !off && !has("a")) {
            opened(w);
        } else {
            const silent = "Steam's logs didn't say why it opened within " + waitFor + " ms";
            note(w, s, "left up: " + (has("a") ? "Steam asks something" : silent));
            back(w, s, s.front);
        }
    });
}
function gaveBack(w, s) {
    s.ours = "";
    s.held = s.raised = false;
    tell("Back", w);
}
// Back up; `front`: in front (where it was when it was minimised), else behind.
function back(w, s, front) {
    const active = workspace.activeWindow;
    gaveBack(w, s);
    s.self = true;
    w.minimized = false;
    s.self = false;
    if (front) {
        workspace.activeWindow = w;
    } else if (active && active !== w) {
        workspace.raiseWindow(active);
    }
}
function opened(w) {
    const s = known.get(w);
    if (s) {
        const shaders = mainSaid > 0 ? ", " + age(mainSaid) + " after the shaders began" : "";
        const late = " (" + age(s.at) + " after it opened" + shaders + ")";
        note(w, s, "came back up" + late + ": taken for the player's, nothing more is hidden");
    }
    off = true;
    for (const [o, s] of known) {
        if (s.held) {
            back(o, s, s.front);
        }
    }
    tell("Opened", w);
}
function judge(w, s) {
    if (s.ours !== "" || s.held || w.minimized) {
        return;
    }
    const kind = kindOf(w);
    if (off) {
        note(w, s, "left up: nothing more is hidden for this launch");
        return;
    }
    if (Date.now() - s.at > lateFor) {
        if (harmless(kind) && s.at > 0) {
            note(w, s, "left up: it got its title only " + age(s.at) + " after it opened");
        }
        return;
    }
    const early = kind === "main" && has("m") && !forShaders(s.at);
    if (early && !logToCome()) {
        // The player's.
        note(w, s, "left up: it opened " + age(mainSaid) + " after the shaders began, so the player did");
        return;
    }
    if (harmless(kind) && !early) {
        hide(w, s);
    } else if (kind === "main" && has("w")) {
        hold(w, s, false);
    } else {
        note(w, s, has("a") ? "left up: Steam asks something" : "left up: not one known to be harmless now");
    }
}
function watch(w, fresh) {
    if (known.has(w)) {
        return;
    }
    if (!isSteams(w)) {
        if (fresh && kindOf(w) === "launching") {
            const kind = w.normalWindow && !w.transient ? "window" : "dialog";
            note(w, {}, "left up: a " + kind + " of a program called " + String(w.resourceClass));
        }
        return;
    }
    const s = {
        at: fresh ? Date.now() : 0,
        ours: "",
        held: false,
        heldAt: 0,
        raised: false,
        front: false,
        self: false,
        asked: false,
        shown: false,
        noted: "",
    };
    known.set(w, s);
    w.captionChanged.connect(function () {
        if ((s.ours !== "" || s.held) && kindOf(w) === "other") {
            note(w, s, "back up: it took another title");
            back(w, s, s.front);
        } else {
            judge(w, s);
        }
    });
    w.minimizedChanged.connect(function () {
        if (s.self || w.minimized) {
            return;
        }
        if (off || has("a") || kindOf(w) === "other") {
            // Hidden again once Steam's question is answered.
            s.asked = !off && s.ours !== "";
            if (off || has("a")) {
                note(w, s, "came back up: " + (off ? "nothing more is hidden" : "Steam needs the player"));
            }
            gaveBack(w, s);
        } else if (s.held) {
            minimise(w, s);
        } else if (harmless(kindOf(w)) && bySteam(w, s)) {
            hide(w, s);
        } else if (kindOf(w) === "main" && has("w") && !has("u") && (!has("m") || logToCome())) {
            hold(w, s, true);
        } else {
            // Also the updater's window: nothing says that Steam raises that itself.
            gaveBack(w, s);
            opened(w);
        }
    });
    if (fresh) {
        judge(w, s);
    }
}
// Nothing more is hidden. What was comes back first, if it is to ("b": what this script minimised,
// "o": also Steam's main window from before the launch): Lodestar waits for `Done`, and may be
// about to quit.
function end() {
    off = true;
    for (const [w, s] of known) {
        const ours = s.ours !== "" || s.held;
        if (has("b") && (ours || (has("o") && w.minimized && kindOf(w) !== "other"))) {
            back(w, s, false);
        }
    }
    callDBus(feed, feedPath, feedIface, "Done");
    unload();
}
// KWin forgets this script once it is back in its own loop. Lodestar does the same at the end, and
// at its next start; neither happens when it crashed.
function unload() {
    alive.stop();
    callDBus("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", scriptName);
}
function take(answer) {
    const parts = String(answer).split(" ");
    const was = letters;
    number = parts[0];
    letters = parts[1] || "";
    heard = Date.now();
    if (has("x")) {
        end();
        return;
    }
    if (has("m") && was.indexOf("m") < 0) {
        mainSince = mainSaid = heard;
    } else if (has("s") && was.indexOf("s") < 0) {
        mainSaid = heard;
    }
    for (const [w, s] of known) {
        const answered = s.asked && !has("a");
        const why = s.held && kindOf(w) === "main" && has("m") ? forShaders(s.heldAt) : s.held;
        if (!off && (why || (answered && !w.minimized)) && harmless(kindOf(w))) {
            hide(w, s);
        }
        s.asked = s.asked && !answered;
    }
    if (was.indexOf("u") >= 0 && !has("u")) {
        // The updater's window closes now; one that stays says something else.
        after(lateFor, function () {
            for (const [w, s] of known) {
                if (s.ours === "update" && !off && !harmless(kindOf(w))) {
                    note(w, s, "back up: still there after Steam's update");
                    back(w, s, s.front);
                }
            }
        });
    }
}
function listen() {
    callDBus(feed, feedPath, feedIface, "Next", number, function (answer) {
        take(answer);
        if (!has("x")) {
            listen();
        }
    });
}
// Those that were open before the launch are left to Lodestar; "Launching…" is this launch's.
for (const w of workspace.windowList()) {
    watch(w, kindOf(w) === "launching");
}
workspace.windowAdded.connect(function (w) {
    watch(w, true);
});
workspace.windowRemoved.connect(function (w) {
    const s = known.get(w);
    if (s && (s.ours !== "" || s.held)) {
        tell("Back", w);
    }
    known.delete(w);
});
// Lodestar answers at least every ten seconds. When it no longer does (it crashed), nothing more
// is hidden, what was comes back, and the script goes.
const alive = new QTimer();
alive.interval = 2000;
alive.timeout.connect(function () {
    if (Date.now() - heard < deadAfter) {
        return;
    }
    off = true;
    for (const [w, s] of known) {
        if (s.ours !== "" || s.held) {
            back(w, s, false);
        }
    }
    unload();
});
alive.start();
listen();
