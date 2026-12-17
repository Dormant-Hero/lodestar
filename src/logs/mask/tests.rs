use super::*;

fn plain() -> Masker {
    Masker::new(&[], None, None, None, &[])
}

#[test]
fn credentials_written_as_such_are_masked() {
    let m = plain();
    let cases = [
        ("GET https://x.org/api?key=abc123&fmt=json", "GET https://x.org/api?key=***&fmt=json"),
        ("https://ra.org/API_GetGame.php?u=me&y=SeCrEt&g=1", "https://ra.org/API_GetGame.php?u=***&y=***&g=1"),
        ("apikey=XYZ done", "apikey=*** done"),
        ("{\"access_token\": \"a b c\", \"n\": 1}", "{\"access_token\": \"***\", \"n\": 1}"),
        ("Authorization: Bearer tok-1", "Authorization: ***"),
        ("Authorization: token tok-4\nnext", "Authorization: ***\nnext"),
        ("header bearer tok-2 sent", "header bearer *** sent"),
        ("X_API_TOKEN=tok3 game.exe", "X_API_TOKEN=*** game.exe"),
        ("run --password hunter2 --x", "run --password *** --x"),
        ("run --api-key \"k k\" --x", "run --api-key \"***\" --x"),
        ("https://bob:pw@romm.lan/api", "https://***@romm.lan/api"),
        ("mail me at a.b+c@mail.example.com.", "mail me at <email>."),
        ("steam: library of account 141203195 (owns 75)", "steam: library of account <steam-account> (owns 75)"),
        ("profile 76561198101468923/games", "profile <steam-account>/games"),
        ("password: Some(\"hunter2\") }", "password: Some(\"***\") }"),
        ("api_key = \"hunter2\"", "api_key = \"***\""),
        ("game +password hunter2 +x", "game +password *** +x"),
        ("steamcmd +login me hunter2 +quit", "steamcmd +login *** *** +quit"),
        ("game -pwd=hunter2 --pass=x2", "game -pwd=*** --pass=***"),
        ("DB_PASS=a MYSQL_PWD=b SSHPASS=c ROMM_PW=d go", "DB_PASS=*** MYSQL_PWD=*** SSHPASS=*** ROMM_PW=*** go"),
        ("setup.exe /password:hunter2 /quiet", "setup.exe /password:*** /quiet"),
        ("X-Api-Key:abc", "X-Api-Key:***"),
        ("?sessionid=s1&sig=s2", "?sessionid=***&sig=***"),
        ("got eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc_DEF-ghi end", "got *** end"),
        ("game '--password=hunter two' -x", "game '--password=***' -x"),
        ("password=p4ss;w0rd#x next", "password=*** next"),
        ("{\"password\":\"ab\\\"cdefgh\"}", "{\"password\":\"***\"}"),
        ("next=%2Fapi%3Fkey%3Dzzz%26a", "next=%2Fapi%3Fkey%3D***"),
        ("-epicusername=\"Real Name\" -epicuserid=0123abc", "-epicusername=\"***\" -epicuserid=***"),
        ("user [U:1:12345678] in", "user [U:1:<steam-account>] in"),
        ("stream 203.0.113.5 Desktop", "stream <ip> Desktop"),
        ("email=someone%40example.org", "email=***"),
        ("to someone%40example.org", "to <email>"),
    ];
    for (text, want) in cases {
        assert_eq!(m.mask(text), want, "{text}");
    }
}

#[test]
fn ordinary_lines_are_left_alone() {
    let m = plain();
    for text in [
        "keyring: opening it, again: no answer",
        "window at x=10 y=20",
        "scan: 120 games in 0.4 s",
        "if a == b then; x >= 2; y := 3",
        "steam: appid=570 started",
        "time 12:30:01",
        "cmake --build . -j8",
        "addon@1.2 loaded",
        "app 1086940 account 12 build 7656119810146892399",
        "LAN host 192.168.1.10:8080 and 10.0.0.2, Mesa 25.2.8",
        "https://store.steampowered.com/app/570",
    ] {
        assert_eq!(m.mask(text), text);
    }
}

#[test]
fn home_user_and_host_are_masked() {
    let m = Masker::new(&[], Some(Path::new("/home/marko")), Some("marko"), Some("markos-pc.fritz.box"), &[]);
    assert_eq!(m.mask("/home/marko/Games/x.exe"), "~/Games/x.exe");
    assert_eq!(m.mask("/home/markov/x"), "/home/markov/x");
    assert_eq!(m.mask(r"C:\users\Marko\AppData"), r"C:\users\<user>\AppData");
    assert_eq!(m.mask("on markos-pc as marko_1"), "on <host> as <user>_1");
    assert_eq!(m.mask("avahi: markos-pc.fritz.box"), "avahi: <host>");
    assert_eq!(m.mask("Markov chains"), "Markov chains");
    assert_eq!(
        m.mask("file:%2Fhome%2Fmarko%2FGames {\"p\":\"\\/home\\/marko\\/x\"}"),
        "file:~%2FGames {\"p\":\"~\\/x\"}"
    );
}

#[test]
fn short_and_common_names_stay_words_but_not_in_user_folders() {
    let m = Masker::new(&[], Some(Path::new("/home/deck")), Some("deck"), Some("ab"), &[]);
    assert_eq!(m.mask("Steam Deck at /home/deck/x on ab"), "Steam Deck at ~/x on ab");
    let m = Masker::new(&[], Some(Path::new("/home/mk")), Some("mk"), None, &[]);
    assert_eq!(
        m.mask(r"C:\users\mk\AppData and /run/media/mk/Disk"),
        r"C:\users\<user>\AppData and /run/media/<user>/Disk"
    );
}

#[test]
fn names_in_any_case_and_only_as_whole_words() {
    let m = Masker::new(&[], Some(Path::new("/home/marko")), Some("marko"), None, &[("max".into(), "<ra-user>")]);
    assert_eq!(m.mask("maximum MAX max"), "maximum <ra-user> <ra-user>");
    // A RetroAchievements name equal to the login name: the home folder is still ~.
    let m = Masker::new(&[], Some(Path::new("/home/marko")), Some("marko"), None, &[("marko".into(), "<ra-user>")]);
    assert_eq!(m.mask("/home/marko/Games"), "~/Games");
    let m = Masker::new(&[], None, Some("jürgen"), None, &[]);
    assert_eq!(m.mask("JÜRGEN Jürgen jürgen"), "<user> <user> <user>");
}

#[test]
fn known_secrets_are_masked_in_every_form() {
    let m = Masker::new(
        &["s3cr3t value".into(), "ab".into(), "Tr0ub4dor&3".into(), "ABCDEF0123".into()],
        None,
        None,
        None,
        &[("RaPlayer".into(), "<ra-user>")],
    );
    assert_eq!(m.mask("got s3cr3t value, s3cr3t%20value, s3cr3t+value"), "got ***, ***, ***");
    assert_eq!(m.mask("{\"x\":\"Tr0ub4dor\\u00263\"} Tr0ub4dor%263 abcdef0123"), "{\"x\":\"***\"} *** ***");
    assert_eq!(m.mask("user raplayer / RaPlayer"), "user <ra-user> / <ra-user>");
    assert_eq!(m.mask("ab stays"), "ab stays");
}

/// A whole report's worth of log (3 MB) is masked quickly: every rule is one pass.
#[test]
fn a_big_log_is_masked_quickly() {
    let m = Masker::new(&["sekret".into()], Some(Path::new("/home/marko")), Some("marko"), Some("pc"), &[]);
    let line = "2026-12-17 15:30:00.000 INFO  lodestar::x: a=1 b: 2 id 76561198101468923 x@y.org /home/marko/x é\n";
    let text = line.repeat(3_000_000 / line.len());
    let t = std::time::Instant::now();
    let out = m.mask(&text);
    assert!(out.len() > 2_000_000);
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    for odd in [
        "@@@@==::--''\"\"",
        "password=",
        "Authorization:",
        "-",
        "--password",
        "x@",
        "://",
        "a://@",
        "basic ",
        "\u{feff}password=x",
        "é@é.com ü:password: ключ",
    ] {
        let _ = m.mask(odd);
    }
}
