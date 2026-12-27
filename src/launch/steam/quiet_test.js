// quiet.js in a made-up KWin (run by quiet.rs's tests with node, `script` before it): its clock,
// timers and windows are the test's, and D-Bus calls are noted.
"use strict";
const assert = require("assert");

function signal() {
    const all = [];
    return { connect: (f) => all.push(f), emit: (...a) => all.slice().forEach((f) => f(...a)) };
}

class Kwin {
    constructor(...open) {
        const me = this;
        this.now = 1e6;
        this.timers = new Set();
        this.told = [];
        this.notes = [];
        this.next = null;
        this.asked = 0;
        this.unloaded = false;
        this.workspace = {
            activeWindow: null,
            windowAdded: signal(),
            windowRemoved: signal(),
            windowList: () => open,
            raiseWindow: (w) => (me.workspace.activeWindow = w),
        };
        class QTimer {
            constructor() {
                this.timeout = signal();
            }
            start() {
                this.due = me.now + this.interval;
                me.timers.add(this);
            }
            stop() {
                me.timers.delete(this);
            }
        }
        const callDBus = (to, _path, _iface, method, value, answer) => {
            if (to === "org.kde.KWin") {
                assert(method === "unloadScript" && value === "lodestar-steam-1-0");
                me.unloaded = true;
            } else if (method === "Next") {
                me.next = answer;
                me.asked++;
            } else if (method === "Note") {
                me.notes.push(value);
            } else {
                me.told.push(value === undefined ? method : method + " " + value);
            }
        };
        const clock = { now: () => me.now };
        this.lodestar = this.window("Lodestar", "lodestar");
        this.workspace.activeWindow = this.lodestar;
        new Function("workspace", "callDBus", "QTimer", "Date", script)(this.workspace, callDBus, QTimer, clock);
    }
    window(caption, cls = "steamwebhelper") {
        const w = { caption, resourceClass: cls, internalId: caption, normalWindow: true, transient: false };
        w.captionChanged = signal();
        w.minimizedChanged = signal();
        let down = false;
        Object.defineProperty(w, "minimized", {
            get: () => down,
            set: (on) => {
                if (on !== down) {
                    down = on;
                    // KWin moves on to another window.
                    if (on && this.workspace.activeWindow === w) {
                        this.workspace.activeWindow = this.lodestar;
                    }
                    w.minimizedChanged.emit();
                }
            },
        });
        return w;
    }
    // A window opens, in front unless `behind`.
    open(caption, behind) {
        const w = this.window(caption);
        if (!behind) {
            this.workspace.activeWindow = w;
        }
        this.workspace.windowAdded.emit(w);
        return w;
    }
    title(w, caption) {
        w.caption = caption;
        w.captionChanged.emit();
    }
    // Brought up by a click or by Steam.
    raise(w) {
        w.minimized = false;
        this.workspace.activeWindow = w.minimized ? this.lodestar : w;
    }
    says(letters) {
        const answer = this.next;
        this.next = null;
        answer("7 " + letters);
    }
    pass(ms) {
        for (const end = this.now + ms; this.now < end; ) {
            this.now += 10;
            for (const t of [...this.timers].filter((t) => t.due <= this.now)) {
                t.due = this.now + t.interval;
                if (t.singleShot) {
                    this.timers.delete(t);
                }
                t.timeout.emit();
            }
        }
    }
    opened() {
        return this.told.some((t) => t.startsWith("Opened"));
    }
}

const tests = {
    "only harmless windows go, as they open"() {
        const k = new Kwin();
        assert(k.open("Launching... <2>\u200e").minimized && !k.open("Sign in to Steam").minimized);
        assert(!k.open("Metaphor - Agreement").minimized && !k.open("Steam - Error").minimized);
        const game = k.window("Launching...", "game");
        k.workspace.windowAdded.emit(game);
        assert(!game.minimized);
        k.says("lmsw");
        assert(k.open("Steam").minimized);
        k.pass(3000);
        assert(!k.opened());
    },
    "a main window is held until the log had time to say why"() {
        const k = new Kwin();
        const update = k.open("Steam");
        assert(update.minimized);
        k.pass(100);
        k.says("luw");
        k.pass(5000);
        assert(update.minimized);
        const l = new Kwin();
        const library = l.open("Steam");
        l.pass(300);
        assert(!library.minimized && l.workspace.activeWindow === library && !l.opened());
        // Shown again meanwhile: still held.
        const again = l.open("Steam");
        l.raise(again);
        assert(again.minimized && !l.opened());
        l.pass(300);
        assert(!again.minimized && !l.opened());
        // Behind what the player types in: it doesn't take the focus.
        const b = l.open("Steam", true);
        l.workspace.activeWindow = l.lodestar;
        l.pass(300);
        assert(!b.minimized && l.workspace.activeWindow === l.lodestar);
    },
    "the updater's window comes back when it stays"() {
        const k = new Kwin();
        k.says("luw");
        const w = k.open("Steam");
        k.says("lw");
        k.pass(900);
        assert(w.minimized);
        k.pass(200);
        assert(!w.minimized && k.workspace.activeWindow === w && !k.opened());
    },
    "a window that becomes something else comes back"() {
        const k = new Kwin();
        const w = k.open("Launching...");
        k.title(w, "Something went wrong");
        assert(!w.minimized && !k.opened() && k.told.includes("Back Launching..."));
        const late = k.open("");
        k.title(late, "Launching...");
        assert(late.minimized);
    },
    "Steam raises its own window for the shaders"() {
        for (const logFirst of [true, false]) {
            const k = new Kwin();
            const w = k.window("Steam");
            k.workspace.windowAdded.emit(w);
            k.pass(300);
            w.minimized = true;
            k.pass(5000);
            if (logFirst) {
                k.says("lmsw");
                k.raise(w);
            } else {
                k.raise(w);
                assert(w.minimized);
                k.pass(100);
                k.says("lmsw");
            }
            k.pass(1000);
            assert(w.minimized && !k.opened(), "log first: " + logFirst);
            k.raise(w);
            assert(!w.minimized && k.opened());
        }
    },
    "Steam may raise a window right after opening it, more than once"() {
        for (const [letters, title] of [["lw", "Launching..."], ["luw", "Steam"], ["lmsw", "Steam"]]) {
            const k = new Kwin();
            k.says(letters);
            const w = k.open(title);
            for (const ms of [0, 50, 250]) {
                k.pass(ms);
                k.raise(w);
                assert(w.minimized && !k.opened(), title + " " + ms);
            }
            k.pass(300);
            k.raise(w);
            assert(!w.minimized && k.opened(), title);
        }
        // The library from before Play, twice for the shaders.
        const l = new Kwin();
        const w = l.window("Steam");
        l.workspace.windowAdded.emit(w);
        l.pass(5000);
        w.minimized = true;
        l.says("lmsw");
        for (const ms of [10, 260]) {
            l.pass(ms);
            l.raise(w);
            assert(w.minimized && !l.opened());
        }
    },
    "a window the player opens stays, and nothing more is hidden"() {
        const k = new Kwin();
        const w = k.open("Launching...");
        k.pass(600);
        k.raise(w);
        assert(!w.minimized && k.opened() && !k.open("Launching...").minimized);
        // A library from before Play, that Lodestar minimised.
        const l = new Kwin();
        const main = l.open("Steam");
        l.pass(300);
        main.minimized = true;
        l.raise(main);
        l.pass(300);
        assert(!main.minimized && l.workspace.activeWindow === main && l.opened());
    },
    "Steam opens its window as the shaders begin; one that comes later is the player's"() {
        const k = new Kwin();
        k.says("lmsw");
        k.pass(400);
        assert(k.open("Steam").minimized);
        const l = new Kwin();
        l.says("lmsw");
        l.pass(600);
        assert(!l.open("Steam").minimized && l.open("Launching...").minimized && !l.opened());
        // The library from before Play: the first click counts.
        const m = new Kwin();
        const main = m.window("Steam");
        m.workspace.windowAdded.emit(main);
        m.pass(5000);
        main.minimized = true;
        m.says("lmsw");
        m.pass(600);
        m.raise(main);
        m.pass(1000);
        assert(!main.minimized && m.workspace.activeWindow === main && m.opened());
        // Opened a moment before the shaders, then given its title once more.
        const n = new Kwin();
        const early = n.open("Steam");
        n.pass(400);
        n.says("lmsw");
        n.title(early, "Steam");
        assert(!early.minimized);
    },
    "Steam's interface may say so before its log"() {
        const k = new Kwin();
        k.says("lmw");
        k.pass(900);
        k.says("lmsw");
        k.pass(400);
        assert(k.open("Steam").minimized, "soon after the log's");
        k.pass(200);
        assert(!k.open("Steam").minimized && !k.opened());
    },
    "between the interface's line and the log's, a window waits for the log"() {
        for (const steams of [true, false]) {
            const k = new Kwin();
            const old = k.window("Steam");
            k.workspace.windowAdded.emit(old);
            k.pass(3000);
            old.minimized = true;
            k.says("lmw");
            k.pass(700);
            const w = k.open("Steam");
            assert(w.minimized);
            k.pass(100);
            k.says("lmw");
            k.pass(steams ? 100 : 200);
            k.says("lmsw");
            k.title(w, "Steam");
            assert(w.minimized === steams && !k.opened());
            const l = new Kwin();
            const main = l.window("Steam");
            l.workspace.windowAdded.emit(main);
            l.pass(3000);
            main.minimized = true;
            l.says("lmw");
            l.pass(700);
            l.raise(main);
            l.pass(steams ? 200 : 300);
            l.says("lmsw");
            l.pass(1000);
            assert(main.minimized === steams && l.opened() === !steams);
        }
    },
    "each decision is noted once, without the window's title"() {
        const noted = (k, ...lines) => assert.deepStrictEqual(k.notes, lines);
        const k = new Kwin();
        const w = k.open("Launching...");
        k.title(w, "Launching...");
        k.open("Friends List");
        noted(
            k,
            "the Launching window hidden, 0 ms after it opened",
            "another window of Steam's left up: not one known to be harmless now",
        );
        k.pass(700);
        k.raise(w);
        k.open("Steam");
        assert.deepStrictEqual(k.notes.slice(2), [
            "the Launching window came back up (700 ms after it opened): taken for the player's, nothing more is hidden",
            "Steam's main window left up: nothing more is hidden for this launch",
        ]);
        const l = new Kwin();
        l.open("Steam");
        l.pass(300);
        l.says("lmsw");
        l.pass(800);
        l.open("Steam");
        noted(
            l,
            "Steam's main window left up: Steam's logs didn't say why it opened within 250 ms",
            "Steam's main window left up: it opened 800 ms after the shaders began, so the player did",
        );
        const a = new Kwin();
        a.open("Steam");
        a.says("a");
        a.pass(300);
        a.raise(a.window("Friends List"));
        noted(a, "Steam's main window left up: Steam asks something");
        const u = new Kwin();
        u.says("luw");
        u.open("Steam");
        u.says("lw");
        u.pass(1100);
        noted(
            u,
            "Steam's main window hidden, 0 ms after it opened (Steam updates itself)",
            "Steam's main window back up: still there after Steam's update",
        );
        const m = new Kwin();
        m.workspace.windowAdded.emit(m.window("Launching...", "steam-beta"));
        m.says("lmsw");
        m.raise(m.open("Steam"));
        noted(
            m,
            "the Launching window left up: a window of a program called steam-beta",
            "Steam's main window hidden, 0 ms after it opened (the game's shaders)",
            "Steam's main window hidden again, 0 ms after it opened (the game's shaders)",
        );
    },
    "a question shows everything until it is answered"() {
        const k = new Kwin();
        const w = k.open("Launching...");
        k.says("a");
        k.raise(w);
        assert(!w.minimized && !k.opened() && !k.open("Launching...").minimized);
        k.says("lw");
        assert(w.minimized);
    },
    "without Lodestar everything comes back"() {
        const k = new Kwin();
        const w = k.open("Launching...");
        k.pass(14000);
        assert(w.minimized && !k.unloaded);
        k.pass(4000);
        assert(!w.minimized && k.workspace.activeWindow === k.lodestar && !k.open("Launching...").minimized);
        assert(k.unloaded && k.timers.size === 0);
        // Also after the player opened Steam.
        const l = new Kwin();
        const mine = l.open("Launching...");
        l.pass(600);
        l.raise(mine);
        l.pass(18000);
        assert(l.opened() && l.unloaded);
    },
    "at the end it hides nothing more and asks no more"() {
        const k = new Kwin();
        const w = k.open("Launching...");
        const asked = k.asked;
        k.says("x");
        k.pass(20000);
        assert(w.minimized && k.asked === asked && !k.open("Launching...").minimized);
        assert(k.told.includes("Done") && k.unloaded && k.timers.size === 0);
        const gone = new Kwin();
        gone.workspace.windowRemoved.emit(gone.open("Launching..."));
        assert.deepStrictEqual(gone.told, ["Hid Launching...", "Back Launching..."]);
    },
    "told to, it brings the windows back before it is done"() {
        for (const [letters, all] of [["xb", false], ["xbo", true]]) {
            const maker = new Kwin();
            const [library, friends] = [maker.window("Steam"), maker.window("Friends List")];
            const k = new Kwin(library, friends);
            const w = k.open("Launching...");
            // By Lodestar's own times, and by the player.
            library.minimized = friends.minimized = true;
            k.workspace.activeWindow = k.lodestar;
            k.says(letters);
            assert(!w.minimized && library.minimized === !all && friends.minimized, letters);
            assert(k.workspace.activeWindow === k.lodestar && !k.opened());
            assert(k.told.indexOf("Back Launching...") < k.told.indexOf("Done"));
        }
    },
    "of the windows open before, only Launching goes"() {
        const maker = new Kwin();
        const [a, b] = [maker.window("Steam"), maker.window("Launching...")];
        new Kwin(a, b);
        assert(!a.minimized && b.minimized);
    },
};
for (const [name, test] of Object.entries(tests)) {
    try {
        test();
    } catch (e) {
        console.error(name + ": " + e.stack);
        process.exit(1);
    }
}
console.log("all fine");
