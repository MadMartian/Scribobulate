//! Lists as people write them, made at random: any indentation, by spaces or tabs, with
//! fences, code and prose among the items that look like items and are none.

use super::*;

/// A list item however it may be indented, and the blocks under it.
#[derive(Clone)]
struct Wild {
    name: usize,
    extra: usize,
    gap: usize,
    tabs: usize,
    task: bool,
    /// Its children count, rather than have bullets.
    counts: bool,
    /// Lines of its own that look like items.
    also: Also,
    under: Vec<Wild>,
}

/// What an item holds besides its first line: something with a number that opens no item.
#[derive(Clone, Copy, PartialEq)]
enum Also {
    Nothing,
    /// A fenced code block.
    Fence,
    /// Code by its indentation, under a blank line.
    Code,
    /// The rest of its paragraph.
    Prose,
}

impl Also {
    /// Its lines, from the item's content on, and how much further they are indented.
    fn lines(self) -> (&'static [&'static str], usize) {
        match self {
            Self::Nothing => (&[], 0),
            Self::Fence => (&["```", "2. decoy", "```"], 0),
            Self::Code => (&["", "2. decoy"], TAB_STOP),
            Self::Prose => (&["1984. decoy"], 0),
        }
    }

    /// What the parser says is written in it.
    fn text(self) -> &'static str {
        match self {
            Self::Nothing => "",
            Self::Fence | Self::Code => "2. decoy\n",
            Self::Prose => "1984. decoy",
        }
    }
}

/// Spaces and tabs from column `from` to column `to`, tabs where `tabs` says so.
fn space(from: usize, to: usize, tabs: &mut usize) -> String {
    let (mut at, mut out) = (from, String::new());
    while at < to {
        let stop = at + TAB_STOP - at % TAB_STOP;
        let tab = *tabs % 2 == 1 && stop <= to;
        *tabs /= 2;
        out.push(if tab { '\t' } else { ' ' });
        at = if tab { stop } else { at + 1 };
    }
    out
}

fn write_wild(
    list: &[Wild],
    first: Option<usize>,
    quote: &str,
    base: usize,
    out: &mut Vec<String>,
) {
    let mut last_content = usize::MAX;
    for (i, node) in list.iter().enumerate() {
        let mut tabs = node.tabs;
        let column = (base + node.extra).min(last_content - 1);
        let marker = first.map_or("-".into(), |first| format!("{}.", first + i));
        let end = column + marker.len();
        // The preview reads a tab after a marker as one space.
        let gap = match node.tabs % 7 {
            1 => "\t".to_string(),
            _ => " ".repeat(node.gap),
        };
        let content = end + gap.len();
        let task = if node.task { "[ ] " } else { "" };
        let indent = space(quote.len(), column, &mut tabs);
        out.push(format!(
            "{quote}{indent}{marker}{gap}{task}item {}",
            node.name
        ));
        let (lines, further) = node.also.lines();
        for line in lines {
            let mut tabs = node.tabs;
            let indent = space(quote.len(), content + further, &mut tabs);
            out.push(match line.is_empty() {
                true => quote.trim_end().to_string(),
                false => format!("{quote}{indent}{line}"),
            });
        }
        write_wild(&node.under, node.counts.then_some(1), quote, content, out);
        last_content = content;
    }
}

/// Per item: how deep it is, its number, all that is written in it and in no item under it.
fn tree_of(text: &str) -> Vec<(usize, Option<u64>, String)> {
    let mut out: Vec<(usize, Option<u64>, String)> = Vec::new();
    let mut open: Vec<Option<u64>> = Vec::new();
    let mut inside: Vec<usize> = Vec::new();
    for event in crate::renderer::NormalizedMd::new(text).parse() {
        match event {
            Event::Start(Tag::List(first)) => open.push(first),
            Event::End(TagEnd::List(_)) => drop(open.pop()),
            Event::Start(Tag::Item) => {
                let depth = open.len();
                let number = open.last_mut().unwrap();
                inside.push(out.len());
                out.push((depth, *number, String::new()));
                *number = number.map(|n| n + 1);
            }
            Event::End(TagEnd::Item) => drop(inside.pop()),
            Event::Text(words) => {
                if let Some(&item) = inside.last() {
                    out[item].2.push_str(&words);
                }
            }
            // dispatch-selector: only the tree of the lists and what names each item.
            _ => {}
        }
    }
    out
}

fn wanted(
    list: &[Wild],
    first: Option<usize>,
    depth: usize,
    out: &mut Vec<(usize, Option<u64>, String)>,
) {
    for (i, node) in list.iter().enumerate() {
        let number = first.map(|first| (first + i) as u64);
        let name = format!("item {}{}", node.name, node.also.text());
        out.push((depth, number, name));
        wanted(&node.under, node.counts.then_some(1), depth + 1, out);
    }
}

/// Whether an item among `list` holds `also`.
fn holds(list: &[Wild], also: Also) -> bool {
    (list.iter()).any(|node| node.also == also || holds(&node.under, also))
}

fn wild_size(node: &Wild) -> usize {
    1 + node.also.lines().0.len() + node.under.iter().map(wild_size).sum::<usize>()
}

/// Do `change` to the list holding the item that starts on line `line`.
fn at_wild(list: &mut Vec<Wild>, mut line: usize, change: &mut dyn FnMut(&mut Vec<Wild>, usize)) {
    for i in 0..list.len() {
        let lines = wild_size(&list[i]);
        if line == 0 {
            return change(list, i);
        }
        if line < lines {
            let own = 1 + list[i].also.lines().0.len();
            return at_wild(&mut list[i].under, line - own, change);
        }
        line -= lines;
    }
}

/// The lines that items start on.
fn item_lines(list: &[Wild]) -> Vec<usize> {
    let mut at = 0;
    let mut lines = Vec::new();
    for node in list {
        lines.push(at);
        let own = at + 1 + node.also.lines().0.len();
        lines.extend(item_lines(&node.under).iter().map(|line| own + line));
        at += wild_size(node);
    }
    lines
}

/// `text` without what a renumbering may change: numbers that open items, indentation,
/// and the space after a marker. A line that only looks like an item is all kept, `if_text`.
fn but_for_numbers(text: &str, if_text: bool) -> Vec<String> {
    text.split('\n')
        .map(|line| {
            let mut rest = line.trim_start_matches([' ', '\t', '>']).to_string();
            let digits = digits_at(&rest);
            if digits > 0 && !(if_text && rest.contains("decoy")) && rest[digits..].starts_with('.')
            {
                rest = format!("#.{}", rest[digits + 1..].trim_start());
            }
            rest
        })
        .collect()
}

/// Whether no line made to look like an item is one to the parser. In a quotation, a tab may
/// have it read one there, and so the preview shows it.
fn decoys_are_text(text: &str) -> bool {
    !(tree_of(text).iter()).any(|(_, _, name)| name.starts_with("decoy"))
}

/// The first number in `text` that is not the one the parser counts there: it, and that one.
/// What is written is read off the line that holds the item's name, by no code under test.
fn miscounted(text: &str) -> Option<(u64, u64)> {
    tree_of(text).iter().find_map(|(_, due, name)| {
        let name = name.strip_prefix("item ")?;
        // Its own text ends where a line of code or prose in it begins, at "2." or "1984.".
        let name = name.strip_suffix("2. decoy\n").unwrap_or(name);
        let name = name.strip_suffix("1984. decoy").unwrap_or(name);
        let ends = format!(" item {name}");
        let mut lines = text.lines().map(|line| line.replace('\t', " "));
        let line = (lines.find(|line| line.ends_with(&ends)))
            .unwrap_or_else(|| panic!("no{ends} in\n{text}"));
        let (before, _) = line.split_once('.').unwrap_or((&line, ""));
        let written = before.trim_start_matches([' ', '>']).parse().ok();
        assert_eq!(written.is_some(), due.is_some(), "{line} in\n{text}");
        written.zip(*due).filter(|(written, due)| written != due)
    })
}

/// Every numbered list in `text` has the numbers the parser counts.
#[track_caller]
fn counts_as_written(text: &str, context: &str) {
    let found = miscounted(text);
    assert!(found.is_none(), "{found:?}: {context}\n--- became\n{text}");
}

/// What may stand above a list, with lines in it that look like items, and what the parser
/// says is written there.
const ABOVE: [&str; 5] = [
    "",
    "```\n2. decoy\n\n3. decoy\n```\n\n",
    "It was\n1984. decoy\n\n",
    "> It was\n> 1984. decoy\n\n",
    "    2. decoy\n\ntext\n\n",
];

/// `text` with the tabs before what each line says made spaces, which read the same.
fn in_spaces(text: &str) -> String {
    let line = |line: &str| {
        let text = line.trim_start_matches([' ', '\t', '>']);
        let mut out = String::new();
        for c in line[..line.len() - text.len()].chars() {
            if c == '\t' {
                out.push_str(&" ".repeat(4 - out.len() % 4));
            } else {
                out.push(c);
            }
        }
        out + &text.replace('\t', " ")
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// However items are indented, an item added anywhere and any branch deleted leave every
/// list counting, every item where it was in the tree, and all else as written.
#[test]
fn any_indentation_still_counts_and_changes_nothing_else() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let (mut trees, mut grew, mut decoyed, mut misread) = (0, 0, [0; 3], 0);
    let rounds = 6000;
    for round in 0..rounds {
        let tabbed = round % 2 == 1;
        let node = |name: usize, roll: &mut dyn FnMut(usize) -> usize| Wild {
            name,
            extra: roll(4),
            gap: if roll(3) == 0 { 1 + roll(4) } else { 1 },
            tabs: if tabbed { roll(1 << 12) } else { 0 },
            task: roll(5) == 0,
            counts: roll(4) != 0,
            also: match roll(9) {
                0 => Also::Fence,
                1 => Also::Code,
                2 => Also::Prose,
                _ => Also::Nothing,
            },
            under: Vec::new(),
        };
        let mut tree = vec![node(1, &mut roll)];
        for name in 2..=(3 + roll(24)) {
            let starts = item_lines(&tree);
            let (line, nested) = (starts[roll(starts.len())], roll(4) == 0);
            let mut new = Some(node(name, &mut roll));
            at_wild(&mut tree, line, &mut |list, i| {
                let new = new.take().unwrap();
                if nested {
                    list[i].under.push(new);
                } else {
                    list.insert(i + 1, new);
                }
            });
        }
        let first = [1, 7, 8, 9, 97, 99][roll(6)];
        let quote = ["", "> ", "> > "][roll(3)];
        // What stands above ends every list, so the edit is as many lines further down.
        let above = ABOVE[roll(ABOVE.len())];
        let mut lines: Vec<String> = above.lines().map(str::to_string).collect();
        let past = lines.len();
        write_wild(&tree, Some(first), quote, quote.len(), &mut lines);
        let text = lines.join("\n");
        let mut whole = Vec::new();
        wanted(&tree, Some(first), 1, &mut whole);
        if tree_of(&text) != whole {
            continue;
        }
        let starts = item_lines(&tree);
        let at = starts[roll(starts.len())];
        let line = past + at;

        // Deleting a branch.
        let (mut rest, mut branch) = (tree.clone(), 0);
        at_wild(&mut rest, at, &mut |list, i| {
            branch = wild_size(&list.remove(i))
        });
        let start: usize = lines[..line].iter().map(|l| l.len() + 1).sum();
        let gone: usize = lines[line..line + branch].iter().map(|l| l.len() + 1).sum();
        let change = Change {
            at: start..start + gone,
            with: "",
            adds_item: false,
        };
        let text_nl = format!("{text}\n");
        let asked = as_asked(&text_nl, &change);
        let done = make(&text_nl, &change, None);
        let if_text = decoys_are_text(&asked);
        assert_eq!(
            but_for_numbers(&done, if_text),
            but_for_numbers(&asked, if_text),
            "line {line} of\n{text}"
        );
        let mut want = Vec::new();
        wanted(&rest, Some(first), 1, &mut want);
        let shape = |tree: &[(usize, Option<u64>, String)]| -> Vec<(usize, bool, String)> {
            tree.iter()
                .map(|(d, n, name)| (*d, n.is_some(), name.clone()))
                .collect()
        };
        if shape(&tree_of(&opening_at_one(&asked))) == shape(&want) {
            trees += 1;
            for (count, also) in decoyed
                .iter_mut()
                .zip([Also::Fence, Also::Code, Also::Prose])
            {
                *count += usize::from(holds(&rest, also));
            }
            grew += usize::from(done.len() != asked.len());
            assert_eq!(
                tree_of(&done),
                want,
                "without line {line} of\n{text}\n--- became\n{done}"
            );
            counts_as_written(&done, &text);
        }

        // Enter at the end of an item, and a word typed in the new one.
        let mut marked = lines.clone();
        marked[line].push('|');
        let marked = marked.join("\n");
        if crate::format::line_continuation(&lines[line], lines[line].chars().count()).is_none() {
            continue;
        }
        let typed = |text: &str| {
            let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
            lines[line + 1].push_str("item 0");
            lines.join("\n")
        };
        let empty = enter_by(&marked, as_asked);
        let asked = typed(&empty);
        let done = typed(&enter(&marked));
        let if_text = decoys_are_text(&asked);
        assert_eq!(
            but_for_numbers(&done, if_text),
            but_for_numbers(&asked, if_text),
            "Enter on line {line} of\n{text}"
        );
        let mut added = tree.clone();
        at_wild(&mut added, at, &mut |list, i| {
            let mut new = list[i].clone();
            new.name = 0;
            list[i].also = Also::Nothing;
            list[i].under.clear();
            list.insert(i + 1, new);
        });
        let mut want = Vec::new();
        wanted(&added, Some(first), 1, &mut want);
        // With tabs about, the parser may read another item otherwise while the new one is
        // empty.
        let levels =
            |text: &str| -> Vec<usize> { tree_of(text).iter().map(|(depth, ..)| *depth).collect() };
        if shape(&tree_of(&asked)) == shape(&want) && levels(&empty) == levels(&asked) {
            trees += 1;
            for (count, also) in decoyed
                .iter_mut()
                .zip([Also::Fence, Also::Code, Also::Prose])
            {
                *count += usize::from(holds(&added, also));
            }
            grew += usize::from(done.len() != asked.len());
            // The parser misreads a few fences that follow others behind tabs, and not
            // the same text in spaces. A list whose numbers cannot change without losing a
            // block that way is left as it is, whole.
            if done == asked && miscounted(&done).is_some() {
                assert!(tabbed);
                let spaced = typed(&enter(&in_spaces(&marked)));
                assert_eq!(tree_of(&spaced), want, "in spaces:\n{spaced}");
                counts_as_written(&spaced, &text);
                misread += 1;
                continue;
            }
            assert_eq!(
                tree_of(&done),
                want,
                "Enter on line {line} of\n{text}\n--- became\n{done}"
            );
            counts_as_written(&done, &text);
        }
    }
    assert!(
        trees > 2500 && grew > 300 && decoyed.iter().all(|&count| count > 500),
        "{trees} checked, {grew} changed width, {decoyed:?} with fences, code and prose in them"
    );
    assert!(misread <= rounds / 5000, "{misread} left uncounted");
}

/// Enter on a line that begins with a number and opens no item, in prose or in code, writes
/// the number after that line's own, and leaves every list around it as it was.
#[test]
fn a_line_that_is_no_item_counts_on_from_itself_alone() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut nested = 0;
    for _ in 0..6000 {
        let quote = ["", "> ", "> > "][roll(3)];
        let numbers = |roll: &mut dyn FnMut(usize) -> usize, indent: &str, first: usize| {
            let count = 1 + roll(3);
            let number = |i, roll: &mut dyn FnMut(usize) -> usize| match i {
                0 => first,
                _ => roll(12),
            };
            (0..count)
                .map(|i| format!("{indent}{}. item", number(i, roll)))
                .collect::<Vec<_>>()
        };
        // A list above, that the lines may be in.
        let mut lines = Vec::new();
        let mut indent = String::new();
        if roll(2) == 0 {
            let first = roll(12);
            lines = numbers(&mut roll, "", first);
            if roll(2) == 0 {
                let marker = lines.last().unwrap().find("item").unwrap();
                indent = " ".repeat(marker);
                nested += 1;
            }
            lines.push(String::new());
        }
        let in_code = roll(3) == 0;
        let above = if in_code { "```" } else { "It was in" };
        lines.push(format!("{indent}{above}"));
        // Only a `1` may interrupt a paragraph.
        let own: Vec<usize> = (0..1 + roll(3)).map(|_| 2 + roll(2000)).collect();
        let which = roll(own.len());
        let (at, number) = (lines.len() + which, own[which]);
        lines.extend(own.iter().map(|n| format!("{indent}{n}. words")));
        if in_code {
            lines.push(format!("{indent}```"));
        }
        // And a list below, straight under it or not, at its level or further out.
        let blank = roll(3);
        lines.extend(vec![String::new(); blank]);
        let first = if blank == 0 { 1 } else { roll(12) };
        let below = if roll(2) == 0 { indent.as_str() } else { "" };
        lines.extend(numbers(&mut roll, below, first));

        for line in &mut lines {
            line.insert_str(0, quote);
        }
        let mut want = lines.clone();
        want.insert(at + 1, format!("{quote}{indent}{}. ", number + 1));
        lines[at].push('|');
        let text = lines.join("\n");
        assert_eq!(enter(&text), want.join("\n"), "Enter in\n{text}");
    }
    assert!(nested > 1000, "{nested} inside an item");
}

/// Text of pieces that make items, blocks and lines, and of characters that the parser, the
/// editor and Unicode each count their own way.
pub(crate) fn odd_text(roll: &mut dyn FnMut(usize) -> usize, pieces: usize) -> String {
    const PIECES: [&str; 34] = [
        "1. ",
        "2. ",
        "9. ",
        "10. ",
        "99) ",
        "1.",
        "- ",
        "* ",
        "> ",
        ">",
        "\n",
        "\n",
        "\n",
        "\n\n",
        "\r\n",
        "\r",
        "\r\r",
        "\n\r",
        "\t",
        " ",
        "   ",
        "    ",
        "a",
        "word",
        "```",
        "<div>",
        "<!--",
        "\0",
        "\u{2028}",
        "\u{2029}",
        "\u{ff11}\u{ff0e} \u{6f22}",
        "e\u{301}",
        "\u{fffc}",
        "\u{1f468}\u{200d}\u{1f469}",
    ];
    (0..pieces).map(|_| PIECES[roll(PIECES.len())]).collect()
}

/// Whatever is in the text and in what replaces a part of it, nothing panics and nothing but
/// numbers and indentation is changed besides.
#[test]
fn odd_characters_stop_nothing_and_are_all_kept() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut counted = 0;
    for _ in 0..20_000 {
        let count = 1 + roll(24);
        let mut text = odd_text(&mut roll, count);
        if roll(2) == 0 {
            text = format!("1. a\n2. b\n{text}\n3. c\n5. d");
        }
        let len = text.chars().count();
        let from = roll(len + 1);
        let to = if roll(2) == 0 {
            from
        } else {
            from + roll(len + 1 - from)
        };
        let count = roll(8);
        let with = odd_text(&mut roll, count);
        let change = Change {
            at: from..to,
            with: &with,
            adds_item: roll(4) == 0,
        };
        let asked = as_asked(&text, &change);
        let done = make(&text, &change, None);
        assert_eq!(
            but_for_digits(&done),
            but_for_digits(&asked),
            "{change:?} in {text:?}"
        );
        counted += usize::from(done != asked);
    }
    assert!(counted > 1000, "{counted} counted");
}
