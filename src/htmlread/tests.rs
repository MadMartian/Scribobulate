//! What each construct is read as, written back as Markdown so that a case reads as what
//! a paste would give.

use super::*;

mod pages;

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    nodes: 10_000,
    link_bytes: 8 * 1024,
    depth: 64,
};

/// The two kinds of caller the reader serves: a fragment, whose ids mean nothing, and a
/// whole document, whose links to itself should keep working.
const FRAGMENT: Options = Options {
    limits: LIMITS,
    keep_ids: false,
};
const DOCUMENT: Options = Options {
    limits: LIMITS,
    keep_ids: true,
};

fn page(html: &str) -> Page {
    read(html, &FRAGMENT).expect("within the limits")
}

fn written(blocks: &[Block]) -> String {
    crate::mdwrite::write(blocks, usize::MAX).expect("no limit to pass")
}

fn markdown(html: &str) -> String {
    written(&page(html).blocks)
}

#[test]
fn every_construct_the_exporter_writes_is_read_back() {
    let source = "# One\n\n## Two\n\nA *b* **c** ~~d~~ ==e== x^2^ H~2~O `f` \
                  [g](h.md \"t\") ![i](j.png)\\\nk\n\n> quote\n>\n> > deeper\n\n\
                  - a\n  - b\n- c\n\n3. x\n4. y\n\n- [x] done\n- [ ] open\n\n\
                  ```rust\nfn f() {}\n\n    g();\n```\n\n___\n\n\
                  | h | i | j | k |\n| --- | :--- | :---: | ---: |\n| 1 | 2 | 3 | 4 |\n\n\
                  <details open>\n<summary>s</summary>\n\nbody\n\n</details>";
    let model = crate::export::doc::build_for_clipboard(source).expect("shallow");
    let html = crate::export::html::fragment(&model);
    assert_eq!(markdown(&html), source);
}

#[test]
fn unknown_elements_give_their_text_and_opaque_ones_nothing() {
    let html = "<p>a <blink>b</blink><script>alert(1)</script><style>p{}</style> c</p>\
                <svg><text>no</text></svg><!-- no --><iframe>no</iframe>";
    let page = page(html);
    assert_eq!(written(&page.blocks), "a b c");
    assert_eq!(page.dropped.opaque, 3);
    assert_eq!(page.dropped.unsupported, 1);
}

#[test]
fn unsafe_destinations_are_dropped_and_their_text_kept() {
    let html = "<a href='javascript:alert(1)'>a</a> <a href=' java\tscript:x'>b</a> \
                <a href='file:///etc/passwd'>c</a> <img src='data:image/png;base64,AA' alt='d'> \
                <a href='//host/share'>e</a> <a href='https://x.example/'>f</a>";
    let page = page(html);
    assert_eq!(written(&page.blocks), "a b c d e [f](https://x.example/)");
    assert_eq!(page.dropped.destinations, 5);
}

#[test]
fn relative_destinations_are_kept_as_written() {
    assert_eq!(
        markdown("<a href='../b.md'>a</a> <img src='img/a%20b.png' alt='c'>"),
        "[a](../b.md) ![c](img/a%20b.png)"
    );
}

#[test]
fn emphasis_in_a_style_is_read_and_one_that_denies_the_tag_wins() {
    assert_eq!(
        markdown(
            "<b style='font-weight:normal'><p>plain <span style='font-weight:700'>bold</span> \
             <span style='font-style:italic'>it</span> \
             <span style='text-decoration:line-through'>gone</span></p></b>"
        ),
        "plain **bold** *it* ~~gone~~"
    );
    assert_eq!(markdown("<em style='font-style:normal'>a</em>"), "a");
}

#[test]
fn emphasis_split_over_elements_is_one_run() {
    assert_eq!(
        markdown("<b>a</b><b> b</b><strong><b>c</b></strong>"),
        "**a bc**"
    );
}

#[test]
fn a_heading_is_not_also_bold() {
    assert_eq!(
        markdown("<h2 style='font-weight:600'>A <em>b</em></h2>"),
        "## A *b*"
    );
    assert_eq!(markdown("<b><h2>A</h2></b>"), "## A");
}

#[test]
fn control_characters_are_left_out() {
    assert_eq!(
        markdown("a&#1;b\u{0}c<pre>d\u{1}\te\r\nf</pre>"),
        "abc\n\n```\nd\te\nf\n```"
    );
}

#[test]
fn a_column_is_aligned_as_its_cells_agree() {
    assert_eq!(
        markdown(
            "<table><tr><th style='text-align:center'>a<th align=right>b<th>c\
             <tr><td style='text-align:center'>1<td align=right>2<td align=left>3\
             <tr><td style='text-align:center'>1<td align=right>2<td align=right>3</table>"
        ),
        "| a | b | c |\n| :---: | ---: | --- |\n| 1 | 2 | 3 |\n| 1 | 2 | 3 |"
    );
}

#[test]
fn whitespace_collapses_and_blank_lines_made_of_breaks_part_paragraphs() {
    assert_eq!(
        markdown("\n  a\n   b&nbsp;&nbsp;c <br> d<br><br>e<br>"),
        "a b c\\\nd\n\ne"
    );
}

#[test]
fn lists_nest_whether_the_inner_one_is_in_the_item_or_beside_it() {
    let nested = "- a\n  - b\n- c";
    assert_eq!(
        markdown("<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>"),
        nested
    );
    assert_eq!(
        markdown("<ul><li>a</li><ul><li>b</li></ul><li>c</li></ul>"),
        nested
    );
    assert_eq!(
        markdown("<ul><li>a<li>b</ul>"),
        "- a\n- b",
        "unclosed items"
    );
}

#[test]
fn a_checkbox_makes_a_task_only_at_the_start_of_an_item() {
    assert_eq!(
        markdown(
            "<ul><li><p><input type=checkbox checked disabled> a</p></li>\
             <li><input type='checkbox'> b</li><li>c <input type=checkbox></li></ul>\
             <input type=checkbox>"
        ),
        "- [x] a\n- [ ] b\n- c"
    );
}

#[test]
fn a_checkbox_drawn_as_a_character_makes_a_task_only_at_the_start_of_an_item() {
    assert_eq!(
        markdown(
            "<ul><li>\u{2611} a</li><li><p><span>\u{2610}</span>&nbsp;<b>b</b></p></li>\
             <li>\u{2612} c</li><li>d \u{2611} e</li><li>\u{2611}f</li></ul>\
             <p>\u{2611} g</p>"
        ),
        "- [x] a\n- [ ] **b**\n- [x] c\n- d \u{2611} e\n- \u{2611}f\n\n\u{2611} g"
    );
}

#[test]
fn code_keeps_its_lines_and_its_language() {
    assert_eq!(
        markdown("<pre><code class='hl language-rust'>\nif a &lt; b {\n  c\n}\n</code></pre>"),
        "```rust\nif a < b {\n  c\n}\n```"
    );
    // One block per line, as an editor copies it.
    assert_eq!(
        markdown(
            "<div style='white-space: pre;'><div><span>a:</span></div>\
             <div>  b</div><br><div>c</div></div>"
        ),
        "```\na:\n  b\n\nc\n```"
    );
    assert_eq!(markdown("<p style='white-space:pre-wrap'>a  b</p>"), "a b");
}

#[test]
fn a_spreadsheet_range_becomes_a_table() {
    let html = "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head>\
        <meta name=Generator content=\"Microsoft Excel 15\"><style>td{color:red}</style></head>\
        <body><!--StartFragment--><table border=0><col width=64 span=2><!--[if gte x]>no<![endif]-->\
        <tr height=20><td class=xl65>Name</td><td>Qty</td></tr>\
        <tr><td>a|b</td><td align=right>1</td></tr>\
        <tr><td></td><td align=right>2</td></tr>\
        <tr><td>&nbsp;</td><td>&nbsp;</td></tr></table><!--EndFragment--></body></html>";
    assert_eq!(
        markdown(html),
        "| Name | Qty |\n| --- | ---: |\n| a\\|b | 1 |\n| | 2 |"
    );
    assert_eq!(page(html).generator.as_deref(), Some("Microsoft Excel 15"));
}

#[test]
fn a_single_column_is_an_ordinary_table_with_one_row_per_row() {
    assert_eq!(
        markdown("<table><tr><td>H<tr><td>a<tr><td><tr><td>b<br>c</table>"),
        "| H |\n| --- |\n| a |\n| |\n| b <br>c |"
    );
}

#[test]
fn spans_expand_to_empty_cells() {
    assert_eq!(
        markdown(
            "<table><tr><th colspan=2>a</th><th>b</th></tr>\
             <tr><td rowspan=2>c</td><td>d</td><td>e</td></tr>\
             <tr><td>f</td><td>g</td></tr><tr><td>h</td></tr></table>"
        ),
        "| a | | b |\n| --- | --- | --- |\n| c | d | e |\n| | f | g |\n| h | | |"
    );
}

#[test]
fn a_cells_blocks_share_its_line_and_its_markup_stays() {
    assert_eq!(
        markdown(
            "<table><tr><th>h</th></tr><tr><td><p>a</p><ul><li><b>b</b></li><li>c</li></ul>\
             </div><table><tr><td>d</td></tr></table></td></tr></table><p>after</p>"
        ),
        "| h |\n| --- |\n| a <br>**b** <br>c <br>d |\n\nafter"
    );
}

#[test]
fn a_disclosure_keeps_its_label_its_state_and_its_body() {
    assert_eq!(
        markdown("<details open><summary>S <b>t</b></summary><p>x</p></details>"),
        "<details open>\n<summary>S t</summary>\n\nx\n\n</details>"
    );
}

#[test]
fn a_whole_document_gives_its_title_and_keeps_its_ids() {
    let html = "<!DOCTYPE html>\n<html lang=en><head><meta charset=utf-8>\
                <title>The &amp;\n title</title></head>\n<body><!-- c -->\
                <h1 id=top>T</h1><p><a href='#top'>up</a> <a href='other.html'>on</a></p></body></html>";
    let document = read(html, &DOCUMENT).expect("within the limits");
    assert_eq!(document.title.as_deref(), Some("The & title"));
    assert!(
        matches!(&document.blocks[0], Block::Heading { id, .. } if id == "top"),
        "{:?}",
        document.blocks
    );
    assert_eq!(
        written(&document.blocks),
        "# T\n\n[up](#top) [on](other.html)"
    );
    let fragment = page(html);
    assert!(matches!(&fragment.blocks[0], Block::Heading { id, .. } if id.is_empty()));
}

#[test]
fn each_limit_stops_the_read_and_is_named() {
    let with = |change: fn(&mut Limits)| {
        let mut options = FRAGMENT;
        change(&mut options.limits);
        options
    };
    let html = "<div><div><p>a</p></div></div>";
    assert_eq!(read(html, &with(|l| l.bytes = 10)), Err(Stopped::TooLarge));
    assert_eq!(
        read(html, &with(|l| l.nodes = 2)),
        Err(Stopped::TooManyNodes)
    );
    assert_eq!(read(html, &with(|l| l.depth = 2)), Err(Stopped::TooDeep));
    assert!(read(html, &with(|l| l.depth = 3)).is_ok());
    assert_eq!(read("<p>a <b", &FRAGMENT), Err(Stopped::CutShort));
}

/// A few bytes of HTML may claim a million cells.
#[test]
fn cells_made_by_spans_count_against_the_node_limit() {
    let wide = "<table><tr>".to_owned() + &"<td colspan=1000>a".repeat(20) + "</table>";
    assert_eq!(read(&wide, &FRAGMENT), Err(Stopped::TooManyNodes));
    let one_wide_row =
        "<table><tr><td colspan=999>a<td>b".to_owned() + &"<tr><td>c".repeat(100) + "</table>";
    assert_eq!(read(&one_wide_row, &FRAGMENT), Err(Stopped::TooManyNodes));
    // Counted before they are made: were they not, this would be forty million.
    let reached = "<table><tr>".to_owned()
        + &"<td colspan=1000 rowspan=65000>".repeat(10)
        + &"<tr>".repeat(4_000);
    assert_eq!(read(&reached, &FRAGMENT), Err(Stopped::TooManyNodes));
    // The same where each row has a cell of its own, which stands past the reached ones.
    let passed = "<table><tr>".to_owned()
        + &"<td colspan=1000 rowspan=65000>".repeat(9)
        + &"<tr><td>a".repeat(200);
    assert_eq!(read(&passed, &FRAGMENT), Err(Stopped::TooManyNodes));
    let lines = "<table><tr><td><pre>".to_owned() + &"a\n".repeat(LIMITS.nodes + 1);
    assert_eq!(read(&lines, &FRAGMENT), Err(Stopped::TooManyNodes));
    // A cell is counted once, so a table of over half the limit is read.
    let large =
        "<table>".to_owned() + &("<tr>".to_owned() + &"<td>".repeat(9) + "<td>x").repeat(600);
    assert!(read(&large, &FRAGMENT).is_ok());
}

#[test]
fn a_cell_that_reaches_past_a_short_row_ends_where_it_says() {
    let table = markdown(
        "<table><tr><td>a<td>b<td rowspan=2>c</tr><tr><td>d</tr>\
         <tr><td>e<td>f<td>g</tr></table>",
    );
    assert_eq!(
        table,
        "| a | b | c |\n| --- | --- | --- |\n| d | | |\n| e | f | g |"
    );
}

#[test]
fn a_style_on_an_item_or_a_row_covers_what_is_in_it() {
    assert_eq!(
        markdown("<ul><li style='font-weight:bold'>a</li></ul>"),
        "- **a**"
    );
    assert_eq!(
        markdown("<table><tr><td>a</tr><tr style='font-style:italic'><td>b</tr></table>"),
        "| a |\n| --- |\n| *b* |"
    );
    // A header cell is its own emphasis.
    assert_eq!(
        markdown("<table><tr style='font-weight:bold'><th>a<td>b</tr></table>"),
        "| a | **b** |\n| --- | --- |"
    );
}

#[test]
fn an_attributes_text_is_one_clean_line() {
    let html = "<p><img src=a.png alt='x\0\n\n y' title='t\n\nu\0'> \
                <a href=b.md title=' v\n\nw '>c</a></p>";
    assert_eq!(markdown(html), "![x y](a.png \"t u\") [c](b.md \"v w\")");
    let label = "<details><summary><img src=a.png alt='x\n\n[y](z)'></summary>b</details>";
    assert_eq!(
        markdown(label),
        "<details>\n<summary>x [y](z)</summary>\n\nb\n\n</details>"
    );
}

#[test]
fn code_in_a_cell_keeps_its_lines() {
    assert_eq!(
        markdown("<table><tr><td>a</tr><tr><td><pre>b\nc</pre></tr></table>"),
        "| a |\n| --- |\n| `b` <br>`c` |"
    );
    assert_eq!(
        markdown("<table><tr><td><div style='white-space:pre'>b\nc</div></table>"),
        "| `b` <br>`c` |\n| --- |"
    );
    // Links among the lines, and the anchors that line numbers are made of.
    assert_eq!(
        markdown("<table><tr><td><pre>b <a href=c.md>d</a></pre></table>"),
        "| `b `[`d`](c.md) |\n| --- |"
    );
    assert_eq!(
        markdown(
            "<table><tr><td><pre><a name=l1></a>a = 1\n<a name=l2></a>b = 2<br>\
             c<div>d</div>e</pre>f</table>"
        ),
        "| `a = 1` <br>`b = 2` <br>`c` <br>`d` <br>`e` <br>f |\n| --- |"
    );
}

#[test]
fn a_head_need_not_be_closed() {
    assert_eq!(
        markdown("<html><head><meta charset=utf-8><body><b>a</b>"),
        "**a**"
    );
    assert_eq!(markdown("<head><title>t</title><p><b>a</b>"), "**a**");
    assert_eq!(
        markdown("<head><title>t</title>\na <b>b</b> c"),
        "a **b** c"
    );
}

/// A link is written again in each paragraph it encloses, so a long one over many would
/// multiply.
#[test]
fn a_links_copies_are_bounded() {
    let within = "<a href='/b'>".to_owned() + &"<p>a</p>".repeat(3) + "</a>";
    assert_eq!(markdown(&within), "[a](/b)\n\n[a](/b)\n\n[a](/b)");
    let long = "b".repeat(8_000);
    let link = format!("<a href='/{long}' title='{long}'>");
    let pieces = 1_000;
    // However a link is made to run on: an element, a line of code, a list without items.
    for html in [
        link.clone() + &"<p>a</p>".repeat(pieces),
        link.clone() + "<h1><pre>" + &"a\n".repeat(pieces),
        link.clone() + "<table><tr><td><pre>" + &"a\n".repeat(pieces),
        link.clone() + "<ul>" + &"a<wbr>".repeat(pieces),
        link.clone() + &"a<br>".repeat(pieces),
    ] {
        let page = page(&html);
        let source = written(&page.blocks);
        // What the budget allows, and what each piece holds beside its link.
        let allowed = LIMITS.bytes + 16 * pieces;
        assert!(source.len() <= allowed, "{}", source.len());
        assert!(source.contains("](/b"), "those that are paid for stay");
        assert!(page.dropped.destinations > pieces / 2);
    }
    let too_long = page(&format!("<a href='/{}'>a</a>", "b".repeat(9_000)));
    assert_eq!(written(&too_long.blocks), "a");
    let long = "b".repeat(9_000);
    assert_eq!(
        written(&page(&format!("<img src='/{long}' alt=a>")).blocks),
        "a"
    );
    let titled = page(&format!("<a href='/b' title='{long}'>a</a>"));
    assert_eq!(written(&titled.blocks), "[a](/b)");
}

/// Where a cell reaches down is forgotten past the table's width, or every later row
/// would be as wide as the widest before it.
#[test]
fn an_empty_row_costs_nothing_for_the_wide_one_above() {
    let table = "<table><tr>".to_owned() + &"<td rowspan=9>".repeat(1_000) + &"<tr>".repeat(100);
    assert!(read(&table, &FRAGMENT).is_ok());
}

/// Runs in time proportional to the input, whatever its shape. Each of these was chosen
/// to make one search per tag run to the end of something.
#[test]
fn hostile_shapes_are_read_in_linear_time() {
    const CEILING: std::time::Duration = std::time::Duration::from_secs(5);
    let options = Options {
        limits: Limits {
            bytes: usize::MAX,
            nodes: usize::MAX,
            link_bytes: 8 * 1024,
            depth: 64,
        },
        keep_ids: false,
    };
    let repeats = 60_000;
    let refused = |why| move |read: &Result<Page, Stopped>| read.as_ref().err() == Some(&why);
    let is_read = |read: &Result<Page, Stopped>| read.is_ok();
    type Outcome<'a> = &'a dyn Fn(&Result<Page, Stopped>) -> bool;
    let too_deep = refused(Stopped::TooDeep);
    let shapes: [(String, Outcome); 13] = [
        ("<!-- a -->".repeat(repeats), &is_read),
        ("</x>".repeat(repeats), &is_read),
        // Many stray close tags, with as many elements open to look through.
        ("<i>".repeat(repeats) + &"</x>".repeat(repeats), &too_deep),
        ("<p>a".repeat(repeats), &is_read),
        // Drawn items within one another, each with all the rest to look through.
        (
            "<div style='mso-list:l0 level1'>".repeat(60)
                + &format!("<i style='{}'>a</i>", "a:b;".repeat(repeats * 10)),
            &is_read,
        ),
        ("&amp".repeat(repeats), &is_read),
        ("&a;&eacute;".repeat(repeats * 12), &is_read),
        ("a & b < c > d ".repeat(repeats), &is_read),
        ("<b>a</b> <i>b</i>".repeat(repeats), &is_read),
        ("<br>".repeat(repeats), &is_read),
        (
            "<ul><li>".to_owned()
                + &"<br>".repeat(repeats)
                + "a"
                + &"<input type=checkbox>".repeat(repeats),
            &is_read,
        ),
        (
            format!("<a href='/{}'>", "b".repeat(8_000)) + &"a<b>b</b>".repeat(repeats),
            &is_read,
        ),
        (
            "<table><tr>".to_owned() + &"<td rowspan=9>".repeat(1_000) + &"<tr>".repeat(100),
            &is_read,
        ),
    ];
    for (shape, is_expected) in shapes {
        let start = std::time::Instant::now();
        let page = read(&shape, &options);
        assert!(is_expected(&page), "{:?}…", &shape[..12]);
        if let Ok(page) = page {
            let _ = written(&page.blocks);
        }
        let took = start.elapsed();
        assert!(took < CEILING, "{:?}… took {took:?}", &shape[..12]);
    }
}

#[test]
fn formats_side_by_side_keep_their_own() {
    for (html, expected) in [
        ("<em>a <strong>b</strong> c</em>", "*a* ***b*** *c*"),
        (
            "<i>The <b>Oak</b> book</i>, 2nd",
            "*The* ***Oak*** *book*, 2nd",
        ),
        ("<b>Name:</b><i> x</i> y", "**Name:** *x* y"),
        ("<i>A</i><b> x</b>", "*A* **x**"),
        ("<i>A</i><b>x</b>", "*A***x**"),
        ("a <b>b c</b><i>d e</i> f", "a **b c***d e* f"),
        ("<b>a:</b><i>b</i>", "a:*b*"),
        ("Yes.<b> </b>I<i>'ll</i> go", "Yes. I'll go"),
        ("<del>see <code>f</code> </del>b", "~~see~~ `f` b"),
        ("<code>a</code><del><code>b</code></del>", "`ab`"),
        ("call <code>f<b>g</b></code>s", "call `fg`s"),
        ("<code><b>a</b><i>b</i><b>`c</b></code>", "`ab`**`` `c ``**"),
        (
            "<code>a<mark>``</mark></code> x <code>&lt;https://x.example&gt; {--b--}</code>",
            "``` a`` ``` x `<https://x.example> {--b--}`",
        ),
        ("<mark>x{</mark> y <mark>}z</mark>", "x{ y ==}z=="),
        ("<mark>a =</mark> b", "a = b"),
        // At the start of a line this would define a link and show nothing.
        ("<a href='/b'><code>a]: c</code></a>", "`a]: c`"),
        ("d <a href='/b'><code>a]: c</code></a>", "d [`a]: c`](/b)"),
        ("a<br><mark>key</mark> b", "a\\\n==key== b"),
    ] {
        assert_eq!(markdown(html), expected, "{html}");
    }
}

/// Runs of text under every mixture of bold and italic, as an editor writes them: whatever
/// formatting has no spelling, the words are the same and no mark shows.
#[test]
fn no_mixture_of_neighbouring_formats_shows_a_mark() {
    const WORDS: [&str; 12] = [
        "a",
        "I",
        " ",
        "Yes.",
        "\u{2019}ll",
        "(",
        ")",
        "\u{201d}",
        "b c",
        " d",
        "e ",
        ":",
    ];
    const TAGS: [(&str, &str); 7] = [
        ("", ""),
        ("<b>", "</b>"),
        ("<i>", "</i>"),
        ("<b><i>", "</i></b>"),
        ("<code>", "</code>"),
        ("<code><b>", "</b></code>"),
        ("<mark>", "</mark>"),
    ];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = |sides: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % sides as u64) as usize
    };
    for _ in 0..40_000 {
        let (mut html, mut words) = (String::new(), String::new());
        for _ in 0..2 + roll(5) {
            let (open, close) = TAGS[roll(TAGS.len())];
            let word = WORDS[roll(WORDS.len())];
            html += &format!("{open}{word}{close}");
            words += word;
        }
        let source = markdown(&html);
        let read = crate::export::doc::build_for_clipboard(&source).expect("shallow");
        let shown: String = read
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(inlines) => Some(crate::export::plain_text(inlines)),
                _ => None,
            })
            .collect();
        // Full stops in a row are shown as an ellipsis.
        let squeezed = |text: &str| {
            text.replace("...", "\u{2026}")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(squeezed(&shown), squeezed(&words), "{html} as {source}");
    }
}

#[test]
fn a_tag_left_open_or_crossed_ends_where_a_browser_ends_it() {
    for (html, expected) in [
        ("<h2>a<h3>b</h2><p>c", "## a\n\n### b\n\nc"),
        ("<h2>a</h3><p>b</p>", "## a\n\nb"),
        (
            "<ul><li><b>a</b><ul><li>b</ul></li></li><li>c</ul>d",
            "- **a**\n  - b\n- c\n\nd",
        ),
        (
            "<b><ul><li>a</b></li><li>c</li></ul>d",
            "- **a**\n- **c**\n\nd",
        ),
        ("<b><p>a</b>b</p>c", "**ab**\n\nc"),
        ("a</br>b", "a\\\nb"),
        ("<b>1 < 2</b> <3<p title='<'>a", "**1 \\< 2** \\<3\n\na"),
        (
            "<a href=http://x.example/>a</a>b",
            "[a](http://x.example/)b",
        ),
        ("<head><bgsound src=x><p>a", "a"),
        ("a<span style='display:none'>b</span>c", "ac"),
        ("<math><mi>x</mi><annotation>TeX</annotation></math>", "x"),
        (
            "<details><summary>Q&amp;A: 3 &lt; 4</summary>a</details>",
            "<details>\n<summary>Q&amp;A: 3 &lt; 4</summary>\n\na\n\n</details>",
        ),
    ] {
        assert_eq!(markdown(html), expected, "{html}");
    }
}

#[test]
fn a_table_keeps_what_is_not_where_it_belongs() {
    for (html, expected) in [
        ("<table><td>a<td>b</table>", "| a | b |\n| --- | --- |"),
        (
            "<table><tr><form><td>a<td>b</form><tr><td>c</table>",
            "| a | b |\n| --- | --- |\n| c | |",
        ),
        (
            "<table>x<tbody><form><tr><td>a</form><div>y</div></table>",
            "x\n\n| a <br>y |\n| --- |",
        ),
        // A cell reaches no further than its section, and zero rows is all of them.
        (
            "<table><thead><tr><th rowspan=2>h<th>i</thead><tbody><tr><td>1<td>2</tbody></table>",
            "| h | i |\n| --- | --- |\n| 1 | 2 |",
        ),
        (
            "<table><tr><td rowspan=0>a<td>b<tr><td>c<tr><td>d</table>",
            "| a | b |\n| --- | --- |\n| | c |\n| | d |",
        ),
        (
            "<table><tr><td>a</tr><tbody style='font-style:italic'><tr><td>b</tbody></table>",
            "| a |\n| --- |\n| *b* |",
        ),
        (
            "<table><tr><td>a<td style='display:none'>b</table>",
            "| a |\n| --- |",
        ),
    ] {
        assert_eq!(markdown(html), expected, "{html}");
    }
}

#[test]
fn code_is_what_the_page_shows_in_a_cell_as_out_of_one() {
    let code = "if x:\n\u{a0}   y  = 1<svg><text>no</text></svg><img src=i alt=pic>";
    assert_eq!(
        markdown(&format!("<pre>{code}</pre>")),
        "```\nif x:\n    y  = 1pic\n```"
    );
    assert_eq!(
        markdown(&format!("<table><tr><td><pre>{code}</pre></table>")),
        "| `if x:` <br>`    y  = 1`![pic](i) |\n| --- |"
    );
}

/// A word processor writes a list as paragraphs that each say how deep they are.
#[test]
fn a_list_drawn_as_paragraphs_is_a_list() {
    let item = |level: usize, marker: &str, text: &str| {
        format!(
            "<p style='text-indent:-18pt;mso-list:l0 level{level} lfo1'><![if !supportLists]>\
             <span><span style='mso-list:Ignore'>{marker}<span>&nbsp;&nbsp; </span></span></span>\
             <![endif]>{text}</p>\n"
        )
    };
    let list = item(1, "1.", "<b>a</b>")
        + &item(2, "\u{b7}", "b")
        + &item(2, "\u{b7}", "c")
        + &item(3, "(a)", "d")
        + &item(1, "2.", "e")
        + &item(1, "o", "f")
        + "<p>g</p>"
        + &item(2, "7)", "h");
    assert_eq!(
        markdown(&list),
        "1. **a**\n   - b\n   - c\n     1. d\n2. e\n\n- f\n\ng\n\n7. h"
    );
    assert_eq!(markdown("<p style='mso-list:none'>a</p>"), "a");
}
