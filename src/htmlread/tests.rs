//! What each construct is read as, written back as Markdown so that a case reads as what
//! a paste would give.

use super::*;

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    nodes: 10_000,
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
        assert!(source.len() < 3 * LIMITS.bytes, "{}", source.len());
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

/// Runs in time proportional to the input, whatever its shape. Each of these was chosen
/// to make one search per tag run to the end of something.
#[test]
fn hostile_shapes_are_read_in_linear_time() {
    const CEILING: std::time::Duration = std::time::Duration::from_secs(5);
    let options = Options {
        limits: Limits {
            bytes: usize::MAX,
            nodes: usize::MAX,
            depth: 64,
        },
        keep_ids: false,
    };
    let repeats = 60_000;
    let refused = |why| move |read: &Result<Page, Stopped>| read.as_ref().err() == Some(&why);
    let is_read = |read: &Result<Page, Stopped>| read.is_ok();
    type Outcome<'a> = &'a dyn Fn(&Result<Page, Stopped>) -> bool;
    let too_deep = refused(Stopped::TooDeep);
    let shapes: [(String, Outcome); 12] = [
        ("<!-- a -->".repeat(repeats), &is_read),
        ("</x>".repeat(repeats), &is_read),
        // Many stray close tags, with as many elements open to look through.
        ("<i>".repeat(repeats) + &"</x>".repeat(repeats), &too_deep),
        ("<p>a".repeat(repeats), &is_read),
        ("&amp".repeat(repeats), &is_read),
        ("&a;&eacute;".repeat(repeats), &is_read),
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
