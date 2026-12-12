use super::*;

const STEAM: MetaSource = MetaSource::Steam;
const CDN: &str = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/extras";

fn t(s: &str) -> Span {
    Span::Text(s.into())
}

fn md(html: &str) -> String {
    from_html(STEAM, html)
}

#[test]
fn parses_headings_paragraphs_and_lists() {
    let b = parse("# Title\n\nHello **world** and *you*.\nSecond line.\n\n- one\n- two\n-\n\n---\n");
    assert_eq!(
        b,
        vec![
            Block::Heading(1, vec![t("Title")]),
            Block::Para(vec![
                t("Hello "),
                Span::Bold("world".into()),
                t(" and "),
                Span::Italic("you".into()),
                t(".\nSecond line."),
            ]),
            Block::Bullet(vec![t("one")]),
            Block::Bullet(vec![t("two")]),
            Block::Rule,
        ]
    );
}

#[test]
fn pictures_and_clips_become_blocks() {
    let b = parse("Intro ![shot](https://x/a.jpg) more\n\n[![](https://x/t.jpg)](https://x/v.webm)");
    assert_eq!(
        b,
        vec![
            Block::Para(vec![t("Intro")]),
            Block::Image { alt: "shot".into(), url: "https://x/a.jpg".into() },
            Block::Para(vec![t("more")]),
            Block::Video { poster: "https://x/t.jpg".into(), url: "https://x/v.webm".into() },
        ]
    );
    let b = parse("![a](https://u/1) ![b](https://u/1) [![](https://u/2)](https://u/v.mp4) [![]()](https://u/w.mp4)");
    assert_eq!(picture_urls(&b), vec!["https://u/1", "https://u/2"]);
    assert_eq!(clip_urls(&b), vec!["https://u/v.mp4", "https://u/w.mp4"]);
}

#[test]
fn links_and_unbalanced_markers() {
    assert_eq!(
        parse("See [the **site**](https://a.b/c) now"),
        vec![Block::Para(vec![
            t("See "),
            Span::Link { text: "the site".into(), url: "https://a.b/c".into(), bold: false },
            t(" now"),
        ])]
    );
    // Unbalanced markers stay text and nothing panics.
    assert_eq!(parse("a * b ** c [d]"), vec![Block::Para(vec![t("a * b ** c [d]")])]);
    assert_eq!(parse(""), vec![]);
    assert_eq!(parse("h\u{e9}llo \u{2014} \u{fc}n\u{ef}code ![\u{e9}](x)").len(), 2);
    for junk in ["\\", "*", "**", "[", "](", "![", "[![](", "\\\\\\", "# ", "#", "- ", "*\\*"] {
        let _ = parse(junk);
    }
}

#[test]
fn escaped_markup_stays_text() {
    // What a store wrote as text can't turn into markup: escaped on the way in, shown as written.
    let raw = "# not a heading *nor italic* **nor bold** [no](https://store.steampowered.com) ![no](https://x) - \\";
    let b = parse(&escape(raw));
    assert_eq!(b, vec![Block::Para(vec![t(raw)])]);
    let html = format!("<p>{}</p><p>- not a list</p><p>---</p>", raw.replace('&', "&amp;"));
    let blocks = parse(&md(&html));
    assert_eq!(
        blocks,
        vec![Block::Para(vec![t(raw)]), Block::Para(vec![t("- not a list")]), Block::Para(vec![t("---")]),]
    );
}

#[test]
fn converts_steam_style_html() {
    let html = format!(
        r#"<p class="bb_paragraph">Set in the <b>early nineties</b>.</p>
        <h2 class="bb_tag">Features</h2>
        <ul class="bb_ul"><li>Secrets &amp; lies</li><li>An <i>immersive</i> story</li><li></li></ul>
        <img class="bb_img" src="{CDN}/b.avif?t=1" alt="[shot]"/>
        <a href="https://store.steampowered.com/app/2">the sequel</a><br>tail"#
    );
    let out = md(&html);
    assert_eq!(
        out,
        format!(
            "Set in the **early nineties**.\n\n## Features\n\n- Secrets & lies\n- An *immersive* story\n-\n\n\
             ![\\[shot\\]]({CDN}/b.avif?t=1)\n\n[the sequel](https://store.steampowered.com/app/2)\ntail"
        )
    );
    let blocks = parse(&out);
    assert_eq!(blocks[1], Block::Heading(2, vec![t("Features")]));
    assert_eq!(blocks[2], Block::Bullet(vec![t("Secrets & lies")]));
    assert_eq!(blocks[4], Block::Image { alt: "[shot]".into(), url: format!("{CDN}/b.avif?t=1") });
    assert_eq!(blocks.len(), 6, "{blocks:?}");
}

#[test]
fn a_lone_less_than_sign_is_text() {
    // A `<` that doesn't start a known tag never cuts off the rest of the description, and a
    // word in angle brackets stays.
    assert_eq!(md("If a < b, press <Enter> to <jump>.<p>Next</p>"), "If a < b, press <Enter> to <jump>.\n\nNext");
    assert_eq!(md("a < b"), "a < b");
    assert_eq!(md("ends with <"), "ends with <");
    assert_eq!(md("<b>bold</b> <bold> <b"), "**bold** <bold> <b");
    assert_eq!(md("1 &lt; 2 &amp;&amp; 3 &gt; 2"), "1 < 2 && 3 > 2");
    assert_eq!(md("x<br/>y<BR>z"), "x\ny\nz");
}

#[test]
fn text_may_start_with_any_character() {
    // A character of more than one byte at the start or right after a tag.
    assert_eq!(md("\u{e9}lan"), "\u{e9}lan");
    assert_eq!(md("Features:<br>\u{2022} Fast<br>\u{2022} Fun"), "Features:\n\u{2022} Fast\n\u{2022} Fun");
    assert_eq!(md("<p>\u{201c}Great\u{201d}</p>"), "\u{201c}Great\u{201d}");
    assert_eq!(md("<h2>\u{65e5}\u{672c}</h2>"), "## \u{65e5}\u{672c}");
    assert_eq!(md("a <\u{e9}"), "a <\u{e9}");
    assert_eq!(md("<b>\u{1f600}</b>\u{2122}"), "**\u{1f600}**\u{2122}");
}

#[test]
fn list_items_with_their_own_bullet_get_one() {
    assert_eq!(
        md("<ul><li>\u{2022} Fast</li><li> \u{2022}Fun</li><li>\u{2022}</li><li>a \u{2022} b</li></ul>"),
        "- Fast\n- Fun\n-\n- a \u{2022} b"
    );
    // (The empty item is dropped when the page reads it.)
    assert_eq!(parse("- Fast\n-\n- b").len(), 2);
}

#[test]
fn bold_or_italic_around_a_link_start() {
    let s = "https://store.steampowered.com/app/1";
    assert_eq!(md(&format!("x<b><a href=\"{s}\"></b></a>")), "x");
    assert_eq!(md(&format!("x<b><a href=\"{s}\"></b>abc</a>")), format!("x[abc]({s})"));
    assert_eq!(md(&format!("x<i><a href=\"{s}\"></i>a\u{e9}</a>")), format!("x[a\u{e9}]({s})"));
    assert_eq!(md(&format!("<b>Key: <a href=\"{s}\">store</a></b> y")), format!("**Key:** [**store**]({s}) y"));
}

#[test]
fn bold_links_stay_bold_links() {
    let s = "https://store.steampowered.com/app/1";
    let link = |text: &str, bold| Span::Link { text: text.into(), url: s.into(), bold };
    let spans = |html: &str| match parse(&md(html)).as_slice() {
        [Block::Para(spans)] => spans.clone(),
        b => panic!("{b:?}"),
    };
    // Steam's [b][url=...]text[/url][/b] and its kin.
    assert_eq!(
        spans(&format!("See <b><a href=\"{s}\">Buy now</a></b> today")),
        [t("See "), link("Buy now", true), t(" today")]
    );
    assert_eq!(
        spans(&format!("<strong>Key: <a href=\"{s}\">store</a> and more</strong>")),
        [Span::Bold("Key:".into()), t(" "), link("store", true), t(" "), Span::Bold("and more".into())]
    );
    assert_eq!(spans(&format!("<i><a href=\"{s}\">x</a></i>")), [link("x", false)]);
    assert_eq!(spans(&format!("<a href=\"{s}\"><b>x</b></a>")), [link("x", true)]);
    // The bold ends inside the link: nothing after it is bold.
    assert_eq!(spans(&format!("<b><a href=\"{s}\">x</b>y</a> z")), [link("xy", true), t(" z")]);
    // A space before bold text goes before its marker.
    assert_eq!(md("x<b> y</b>"), "x **y**");
    // A link that isn't kept leaves its text in the bold around it.
    assert_eq!(spans("<b>a <a href=\"https://example.com/\">b</a> c</b>"), [Span::Bold("a b c".into())]);
    for html in [format!("<b><a href=\"{s}\">Buy</a></b>"), format!("<i>see <a href=\"{s}\">x</a></i>")] {
        let out = md(&html);
        assert!(parse(&out).iter().all(|b| !format!("{b:?}").contains("](")), "{out}");
    }
}

#[test]
fn steam_clips_become_clip_blocks() {
    let html = format!(
        r#"<p>Before</p><video class="bb_img" autoplay muted loop playsinline poster="{CDN}/x.poster.avif?t=1">
        <source src="{CDN}/x.webm?t=1" type="video/webm"><source src="{CDN}/x.mp4?t=1" type="video/mp4">
        Your browser cannot play this</video><p>After</p>"#
    );
    let out = md(&html);
    assert_eq!(out, format!("Before\n\n[![]({CDN}/x.poster.avif?t=1)]({CDN}/x.webm?t=1)\n\nAfter"));
    let blocks = parse(&out);
    assert_eq!(
        blocks[1],
        Block::Video { poster: format!("{CDN}/x.poster.avif?t=1"), url: format!("{CDN}/x.webm?t=1") }
    );
    // No still: the clip alone. No clip: nothing is left behind.
    assert_eq!(md(&format!(r#"<video src="{CDN}/y.mp4"></video>"#)), format!("[![]()]({CDN}/y.mp4)"));
    assert_eq!(parse(&md(&format!(r#"<video src="{CDN}/y.mp4"></video>"#))).len(), 1);
    assert_eq!(md(&format!("<video poster=\"{CDN}/p.jpg\"></video>x")), "x");
}

#[test]
fn only_https_on_the_stores_hosts() {
    for ok in [
        "https://shared.akamai.steamstatic.com/a.jpg",
        "https://cdn.cloudflare.steamstatic.com/steam/apps/1/x.gif?t=2",
        "https://steamcdn-a.akamaihd.net/steam/apps/1/x.png",
        "https://SHARED.FASTLY.STEAMSTATIC.COM/a.webm",
    ] {
        assert!(allowed(STEAM, Use::Media, ok), "{ok}");
    }
    for bad in [
        "http://shared.akamai.steamstatic.com/a.jpg",
        "file:///home/user/a.png",
        "/home/user/a.png",
        "https://192.168.1.10/a.jpg",
        "https://10.0.0.1/a.jpg",
        "https://localhost/a.jpg",
        "https://[::1]/a.jpg",
        "https://steamstatic.com.evil.example/a.jpg",
        "https://evilsteamstatic.com/a.jpg",
        "https://user@shared.akamai.steamstatic.com/a.jpg",
        "https://shared.akamai.steamstatic.com:8443/a.jpg",
        "https://shared.akamai.steamstatic.com/a b.jpg",
        "https://shared.akamai.steamstatic.com/a).jpg",
        "https://example.com/a.jpg",
        "https://store.steampowered.com/a.jpg",
        "https:///a.jpg",
        "",
    ] {
        assert!(!allowed(STEAM, Use::Media, bad), "{bad}");
    }
    assert!(allowed(STEAM, Use::Link, "https://store.steampowered.com/app/1"));
    assert!(allowed(STEAM, Use::Link, "https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fexample.com"));
    assert!(!allowed(STEAM, Use::Link, "https://example.com/"));
    assert!(!allowed(STEAM, Use::Link, "javascript:alert(1)"));
    assert!(link_allowed("https://store.steampowered.com/news"));
    assert!(!link_allowed("http://store.steampowered.com/news"));
}

#[test]
fn foreign_pictures_and_links_are_dropped() {
    let html = r#"<p>Look <img src="http://shared.akamai.steamstatic.com/a.jpg"> and
        <img src="https://192.168.0.2/b.jpg"><img src="file:///etc/passwd"><img src="/c.jpg">
        <video poster="https://example.com/p.jpg"><source src="https://example.com/v.webm"></video>
        <a href="https://example.com/">our site</a>, <a href="http://store.steampowered.com/">store</a>,
        <a href="file:///x">file</a></p>"#;
    assert_eq!(md(html), "Look and our site, store, file");
    // Protocol-relative addresses are https.
    assert_eq!(
        md("<img src=//shared.akamai.steamstatic.com/x.jpg>"),
        "![](https://shared.akamai.steamstatic.com/x.jpg)"
    );
    // A linked picture stays a picture, its link isn't text.
    let out = md(&format!(r#"<a href="https://store.steampowered.com/app/1"><img src="{CDN}/i.jpg"></a>"#));
    assert_eq!(out, format!("![]({CDN}/i.jpg)"));
}

#[test]
fn html_edge_cases() {
    assert_eq!(md(""), "");
    assert_eq!(md("<script>alert(1)</script>Hi<STYLE>p{}</style>!"), "Hi!");
    assert_eq!(md("<script>never closed"), "");
    assert_eq!(md("a<iframe src=\"https://evil.example/\">fallback text</IFRAME>b"), "ab");
    assert_eq!(md("plain &#8217; &#x41; &unknown; text"), "plain \u{2019} A &unknown; text");
    assert_eq!(md("a &copy; b &trade;"), "a \u{a9} b \u{2122}");
    // Markers never stay open past a block, and empty ones vanish.
    assert_eq!(md("<p>unclosed <b>bold</p><p>next</p>"), "unclosed **bold**\n\nnext");
    assert_eq!(md("<b></b>x<i> </i>"), "x");
    assert_eq!(md("<b>a </b>b"), "**a** b");
    assert_eq!(md("<!-- a comment <b> -->text"), "text");
    for junk in ["<<<>>>&&&<a href=>x</a><img>", "<", "<a", "<img src=\"", "&#xFFFFFFFF;", "<video><source>"] {
        let _ = parse(&md(junk));
    }
}

#[test]
fn unclosed_tags_take_linear_time() {
    // About a megabyte each of what made the converter look ahead to the end at every tag.
    for html in ["a <".repeat(350_000), "<b ".repeat(350_000), "<script></SCRIPT>".repeat(60_000)] {
        let t = std::time::Instant::now();
        let _ = md(&html);
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?} for {}", t.elapsed(), &html[..20]);
    }
    assert_eq!(md("<SCRIPT>x</Script>y<b"), "y<b");
}

#[test]
fn captions_stay_on_one_line() {
    let out = md(&format!("<img alt=\"a\n\n# H\tb\" src=\"{CDN}/a.jpg\">"));
    assert_eq!(out, format!("![a \\# H b]({CDN}/a.jpg)"));
    assert_eq!(parse(&out), vec![Block::Image { alt: "a # H b".into(), url: format!("{CDN}/a.jpg") }]);
}

#[test]
fn long_text_is_cut_at_a_paragraph() {
    let para = "word ".repeat(40);
    let long: String = (0..400).map(|_| format!("<p>{para}</p>")).collect();
    let out = md(&long);
    assert!(out.chars().count() <= MAX_CHARS, "{}", out.chars().count());
    assert!(out.ends_with("word"), "cut between paragraphs");
    assert_eq!(truncate("one\n\ntwo ![a](https://x/y.jpg)\n\nthree", 20), "one");
    assert_eq!(truncate("short", 20), "short");
    assert_eq!(truncate("one two three", 9), "one two");
}

#[test]
fn store_text_is_escaped() {
    // Markup characters in the store's text are written escaped, so they stay text.
    assert_eq!(
        md("<p># not a heading *nor italic* [no](https://store.steampowered.com) \\ ![x](y)</p><p>- no list</p>"),
        "\\# not a heading \\*nor italic\\* \\[no\\](https://store.steampowered.com) \\\\ !\\[x\\](y)\n\n\\- no list"
    );
    assert_eq!(escape("a*b"), "a\\*b");
}

/// Many generated descriptions (tags, entities, markup characters, text of every width) go
/// through the converter and the parser without a panic, and stay within the length limit.
#[test]
fn generated_descriptions_never_panic() {
    const PIECES: &[&str] = &[
        "<b>",
        "</b>",
        "<i>",
        "</i>",
        "<strong>",
        "</em>",
        "<p>",
        "</p>",
        "<br>",
        "<br/>",
        "<li>",
        "</li>",
        "<ul>",
        "<h2>",
        "</h2>",
        "<hr>",
        "<a href=\"https://store.steampowered.com/app/1\">",
        "<a href='https://evil.example/'>",
        "</a>",
        "<img src=\"https://shared.akamai.steamstatic.com/a.jpg\" alt=\"\u{e9}\">",
        "<img src=http://x/y.png>",
        "<video poster=\"https://shared.akamai.steamstatic.com/p.jpg\">",
        "<source src=\"https://shared.akamai.steamstatic.com/v.webm\">",
        "</video>",
        "<script>",
        "</script>",
        "<style>",
        "<iframe>",
        "<!--",
        "-->",
        "<",
        ">",
        "<b",
        "<a ",
        "</",
        "<Enter>",
        "&amp;",
        "&lt;",
        "&#x1F600;",
        "&#99999999;",
        "&",
        "&nbsp;",
        "\u{e9}",
        "\u{65e5}\u{672c}",
        "\u{1f600}",
        "\u{2122}",
        "\u{2022}",
        "\u{201c}",
        "\u{201d}",
        "\u{2014}",
        "\\",
        "*",
        "**",
        "[",
        "](",
        "![",
        "[![](",
        ")",
        "#",
        "- ",
        "---",
        "\n",
        " ",
        "  ",
        "word",
        "x",
        "\u{a0}",
    ];
    // Every other description only nests bold, italic and links, where markers and links
    // interact.
    const NESTING: &[&str] = &[
        "<b>",
        "</b>",
        "<i>",
        "</i>",
        "<a href=\"https://store.steampowered.com/app/1\">",
        "</a>",
        "x",
        "\u{e9}",
        " ",
    ];
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for i in 0..20_000 {
        let pieces = if i % 2 == 0 { PIECES } else { NESTING };
        let len = 1 + next(40);
        let html: String = (0..len).map(|_| pieces[next(pieces.len())]).collect();
        let run = std::panic::catch_unwind(|| {
            let out = md(&html);
            assert!(out.chars().count() <= MAX_CHARS);
            let _ = parse(&out);
            // Stored text could also come from another version: the parser takes anything.
            let _ = parse(&html);
        });
        assert!(run.is_ok(), "panicked on {html:?}");
    }
}
