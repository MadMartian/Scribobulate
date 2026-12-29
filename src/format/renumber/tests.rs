//! The renumbering as a pure function: cases, and random lists.

use super::*;

pub(in crate::format) mod wild;

/// `text` after `change`, with its lists counted.
fn make(text: &str, change: &Change<'_>, apart: Option<&TakenApart>) -> String {
    let done = renumbered(text, change, apart);
    let mut chars: Vec<char> = text.chars().collect();
    chars.splice(change.at.clone(), done.with.chars());
    for splice in done.splices.iter().rev() {
        chars.splice(splice.at.clone(), splice.with.chars());
    }
    chars.into_iter().collect()
}

/// The text once what stands between the two `|` is deleted.
fn delete(marked: &str) -> String {
    let parts: Vec<&str> = marked.split('|').collect();
    let [before, gone, after] = parts[..] else {
        panic!("two marks: {marked:?}");
    };
    let from = before.chars().count();
    make(
        &format!("{before}{gone}{after}"),
        &Change {
            at: from..from + gone.chars().count(),
            with: "",
            adds_item: false,
        },
        None,
    )
}

/// The text once Enter is pressed at `|`, by the rule Enter uses.
fn enter(marked: &str) -> String {
    enter_by(marked, |text, change| make(text, change, None))
}

/// `change` made as it was asked for, with nothing counted.
fn as_asked(text: &str, change: &Change<'_>) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    chars.splice(change.at.clone(), change.with.chars());
    chars.into_iter().collect()
}

fn enter_by(marked: &str, make: impl Fn(&str, &Change<'_>) -> String) -> String {
    let at = marked.find('|').expect("a caret");
    let text = marked.replacen('|', "", 1);
    let from = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = text[from..].split('\n').next().unwrap_or("");
    let caret = text[..at].chars().count();
    let column = text[from..at].chars().count();
    match crate::format::line_continuation(line, column).expect("a list item") {
        crate::format::LineContinuation::Continue {
            marker,
            replace,
            trim,
        } => make(
            &text,
            &Change {
                at: caret - trim..caret + replace,
                with: &format!("\n{marker}"),
                adds_item: true,
            },
        ),
        crate::format::LineContinuation::Clear { line_len } => make(
            &text,
            &Change {
                at: caret - column..caret - column + line_len,
                with: "",
                adds_item: false,
            },
        ),
    }
}

#[test]
fn an_added_item_moves_the_rest_on() {
    for (text, want) in [
        // The reported case.
        (
            "1. First|\n2. Second\n3. Third",
            "1. First\n2. \n3. Second\n4. Third",
        ),
        ("1. a|b\n2. c", "1. a\n2. b\n3. c"),
        // The first number, the delimiter and the task boxes are the reader's.
        ("5) a|\n6) b", "5) a\n6) \n7) b"),
        ("1. [x] a|\n2. [x] b", "1. [x] a\n2. [ ] \n3. [x] b"),
        // Nested lists count on their own, whichever level the item joins.
        (
            "1. a\n   1. x|\n   2. y\n2. b",
            "1. a\n   1. x\n   2. \n   3. y\n2. b",
        ),
        (
            "1. a|\n   1. x\n   2. y\n2. b",
            "1. a\n2. \n   1. x\n   2. y\n3. b",
        ),
        (
            "- p\n  1. x|\n  2. y\n- q",
            "- p\n  1. x\n  2. \n  3. y\n- q",
        ),
        // Quotations, to any depth, and one inside an item.
        ("> 1. a|\n> 2. b", "> 1. a\n> 2. \n> 3. b"),
        ("> > 1. a|\n> > 2. b", "> > 1. a\n> > 2. \n> > 3. b"),
        ("1. a|\n   > q\n2. b", "1. a\n2. \n   > q\n3. b"),
        // What does not end a list.
        (
            "1. a|\n\n2. b\n\n   more\n\n3. c",
            "1. a\n2. \n\n3. b\n\n   more\n\n4. c",
        ),
        (
            "1. a|\n   ```\n   2. code\n   ```\n2. b",
            "1. a\n2. \n   ```\n   2. code\n   ```\n3. b",
        ),
        ("1. a|\nlazy\n2. b", "1. a\n2. \nlazy\n3. b"),
        // What does.
        ("1. a|\n2) b", "1. a\n2. \n2) b"),
        ("1. a|\n- b\n2. c", "1. a\n2. \n- b\n2. c"),
        ("1. a|\n\n# H\n\n2. b", "1. a\n2. \n\n# H\n\n2. b"),
        ("1. a|\n\ntext\n\n2. b", "1. a\n2. \n\ntext\n\n2. b"),
        // Line endings and characters wider than a byte.
        ("1. é|\r\n2. ü\r\n3. c", "1. é\n2. \r\n3. ü\r\n4. c"),
    ] {
        assert_eq!(enter(text), want, "{text:?}");
    }
}

#[test]
fn deleting_items_closes_the_gap() {
    for (text, want) in [
        // The reported case, by each way of selecting the line.
        ("1. a\n|2. b\n|3. c", "1. a\n2. c"),
        ("1. a|\n2. b|\n3. c", "1. a\n2. c"),
        ("1. a\n2. |b\n3. |c", "1. a\n2. c"),
        ("1. a\n|2. b\n3. c\n|4. d\n5. e", "1. a\n2. d\n3. e"),
        // The first number stays with the list.
        ("|1. a\n|2. b\n3. c", "1. b\n2. c"),
        ("|5. a\n6. b\n|7. c", "5. c"),
        // Nested, and through the level above.
        ("1. a\n|   1. x\n|   2. y\n2. b", "1. a\n   1. y\n2. b"),
        (
            "1. a\n|2. b\n   1. x\n|   2. y\n3. c",
            "1. a\n   1. y\n2. c",
        ),
        ("> 1. a\n|> 2. b\n|> 3. c", "> 1. a\n> 2. c"),
        ("> 1. a\n> |2. b\n> |3. c", "> 1. a\n> 2. c"),
        ("1. a\n\n|2. b\n\n|3. c", "1. a\n\n2. c"),
    ] {
        assert_eq!(delete(text), want, "{text:?}");
    }
}

/// Two lists that become one count on from the first of them.
#[test]
fn lists_that_run_together_are_counted_as_one() {
    for (text, want) in [
        ("1. a\n\n|text\n\n|1. b\n2. c", "1. a\n\n2. b\n3. c"),
        ("4. a\n5. b\n|# H\n|1. c", "4. a\n5. b\n6. c"),
        ("1. a\n|- b\n|1. c\n1. d", "1. a\n2. c\n3. d"),
        // Three, and with an item gone as well.
        ("1. a\n|# H\n1. b\n# H\n|1. c\n2. d", "1. a\n2. c\n3. d"),
        // Nested: under one item, or under two that lose what parted them.
        (
            "1. a\n   1. x\n\n|   text\n\n|   1. y\n1. b",
            "1. a\n   1. x\n\n   2. y\n1. b",
        ),
        (
            "1. a\n   1. x\n|2. b\n|   1. y\n3. c",
            "1. a\n   1. x\n   2. y\n2. c",
        ),
        ("> 1. a\n>\n|> text\n>\n|> 1. b", "> 1. a\n>\n> 2. b"),
        // Not one list after all.
        ("1. a\n\n|text\n\n|1) b\n5) c", "1. a\n\n1) b\n5) c"),
        ("1. a\n\n|text\n\n|> 1. b", "1. a\n\n> 1. b"),
        // One list all along.
        ("1. a\n\n|   more\n\n|1. b", "1. a\n\n1. b"),
    ] {
        assert_eq!(delete(text), want, "{text:?}");
    }
    // By Enter on the empty item that parted them, and by a paste over what did.
    assert_eq!(enter("1. a\n- |\n1. b"), "1. a\n\n2. b");
    assert_eq!(enter("1. a\n> |\n1. b"), "1. a\n\n2. b");
    assert_eq!(paste("1. a\n|# H\n|1. b\n", "1. x\n"), "1. a\n2. x\n3. b\n");
    assert_eq!(paste("1. a\n|# H\n|1. b\n", "x\n"), "1. a\nx\n2. b\n");
}

/// One list that becomes two loses nothing by it.
#[test]
fn a_list_that_parts_keeps_its_numbers() {
    for pasted in ["# H\n", "- x\n", "\ntext\n\n"] {
        assert_eq!(
            paste("1. a\n|2. b\n4. c\n", pasted),
            format!("1. a\n{pasted}2. b\n4. c\n")
        );
    }
    // An item that goes in the same edit takes the first number of its list with it to
    // neither part: each starts from it.
    assert_eq!(
        paste("1. a\n|2. b\n|3. c\n4. d\n", "# H\n"),
        "1. a\n# H\n1. c\n2. d\n"
    );
}

/// Text below the edit that was no item, and is none, is not made to count as one.
#[test]
fn a_number_that_only_continues_a_paragraph_is_text() {
    assert_eq!(
        enter("1. a|\n2. b\n\n   para\n   5. x\n   1. y"),
        "1. a\n2. \n3. b\n\n   para\n   5. x\n   1. y"
    );
}

#[test]
fn ending_an_item_with_enter_closes_the_gap() {
    assert_eq!(enter("1. a\n2. |\n3. c\n4. d"), "1. a\n\n2. c\n3. d");
    assert_eq!(
        enter("1. a\n   1. x\n   2. |\n   3. z\n2. b"),
        "1. a\n   1. x\n\n   2. z\n2. b"
    );
}

/// The text once `pasted` replaces what stands between the two `|`, or goes in at one.
fn paste(marked: &str, pasted: &str) -> String {
    let parts: Vec<&str> = marked.split('|').collect();
    let (before, gone, after) = match parts[..] {
        [before, after] => (before, "", after),
        [before, gone, after] => (before, gone, after),
        _ => panic!("one or two marks: {marked:?}"),
    };
    let from = before.chars().count();
    make(
        &format!("{before}{gone}{after}"),
        &Change {
            at: from..from + gone.chars().count(),
            with: pasted,
            adds_item: false,
        },
        None,
    )
}

#[test]
fn pasted_items_take_their_place_in_the_list() {
    for (text, pasted, want) in [
        // Moving an item up, and down.
        ("1. a\n|2. b\n", "3. c\n", "1. a\n2. c\n3. b\n"),
        ("1. b\n2. c\n|", "1. a\n", "1. b\n2. c\n3. a\n"),
        // Several, and from a list that started elsewhere.
        ("1. a\n|2. b\n", "7. x\n8. y\n", "1. a\n2. x\n3. y\n4. b\n"),
        // The first number is the list's, not the paste's.
        ("|5. a\n6. b\n", "9. x\n", "5. x\n6. a\n7. b\n"),
        // Without a line break of its own, on an empty line or after a line's end.
        ("1. a\n|\n2. b", "3. c", "1. a\n2. c\n3. b"),
        ("1. a|\n2. b", "\n3. c", "1. a\n2. c\n3. b"),
        // Nested: the item brings its own list along, or joins one.
        (
            "1. a\n|2. b\n",
            "3. c\n   1. x\n   2. y\n",
            "1. a\n2. c\n   1. x\n   2. y\n3. b\n",
        ),
        (
            "1. a\n|   1. x\n   2. y\n2. b\n",
            "   3. z\n",
            "1. a\n   1. z\n   2. x\n   3. y\n2. b\n",
        ),
        // In place of others.
        ("1. a\n|2. b\n3. c\n|4. d\n", "9. x\n", "1. a\n2. x\n3. d\n"),
        // Every word and line arrives; only numbers are touched.
        (
            "> 1. a\n|> 2. b\n",
            "> 3. é **x**\r\n>\r\n>    more\r\n",
            "> 1. a\n> 2. é **x**\r\n>\r\n>    more\r\n> 3. b\n",
        ),
    ] {
        assert_eq!(paste(text, pasted), want, "{text:?} + {pasted:?}");
    }
}

#[test]
fn a_paste_that_joins_no_list_lands_as_it_is() {
    for (text, pasted) in [
        ("para\n\n|", "3. c\n5. d\n"),
        ("- a\n|- b\n", "3. c\n"),
        ("1. a\n2. b\n\n# H\n\n|", "4. x\n9. y\n"),
        ("1. a\n|2. b\n", "   text\n"),
        ("1. a\n|3. b\n", "- c\n"),
        // Nested under an item that has no list yet.
        ("1. a\n|2. b\n", "\n   4. x\n   9. y\n"),
    ] {
        assert_eq!(paste(text, pasted), text.replacen('|', pasted, 1));
    }
}

#[test]
fn a_character_is_found_again_past_the_changes() {
    let splice = |at, with: &str| Splice {
        at,
        with: with.to_string(),
    };
    let splices = [splice(2..3, "10"), splice(8..10, "9")];
    let places = [0, 2, 3, 8, 9, 10, 12];
    assert_eq!(
        places.map(|at| moved(&splices, at)),
        [0, 2, 4, 9, 10, 10, 12]
    );
}

#[test]
fn whole_lines_start_and_end_at_a_lines_ends() {
    for (before, text, after, want) in [
        ("", "1. a\n", "2. b", true),
        ("> ", "1. a", "\r", true),
        ("   ", "1. a", "", true),
        ("1. a", "\n2. b", "", true),
        ("1. a", "2. b\n", "", false),
        ("", "1. a", "2. b", false),
    ] {
        assert_eq!(is_whole_lines(before, text, after), want, "{text:?}");
    }
}

/// However a list was numbered, it is put in sequence once an item joins or leaves it,
/// before the edit as well as after it.
#[test]
fn the_whole_list_is_put_in_sequence() {
    assert_eq!(enter("1. a\n1. b|\n1. c"), "1. a\n2. b\n3. \n4. c");
    assert_eq!(enter("3. a\n9. b\n2. c|"), "3. a\n4. b\n5. c\n6. ");
    assert_eq!(
        delete("1. a\n2. b\n2. c\n|3. d\n|9. e"),
        "1. a\n2. b\n3. c\n4. e"
    );
    // Only the lists it joined or left: not one nested in them, nor the one they are in.
    assert_eq!(
        delete("1. a\n   1. x\n   1. y\n|1. b\n|1. c"),
        "1. a\n   1. x\n   1. y\n2. c"
    );
    assert_eq!(
        delete("1. a\n   1. x\n|   1. y\n|   1. z\n1. b"),
        "1. a\n   1. x\n   2. z\n1. b"
    );
    // Nor any at all when no item came or went.
    assert_eq!(delete("1. a\n|\n|1. b"), "1. a\n1. b");
}

/// A backslash makes a number ordinary text, which is how to write one out of order.
#[test]
fn an_escaped_marker_is_text() {
    assert_eq!(crate::format::line_continuation("1\\. text", 8), None);
    assert_eq!(
        enter("1. a|\n\n1\\. x\n3\\. y\n2\\. z"),
        "1. a\n2. \n\n1\\. x\n3\\. y\n2\\. z"
    );
    assert_eq!(delete("1\\. x\n|3\\. y\n|5\\. z"), "1\\. x\n5\\. z");
    assert_eq!(paste("1. a\n|2. b\n", "7\\. x\n"), "1. a\n7\\. x\n2. b\n");
}

/// Nine items, then a tenth, with `under` below the ninth.
fn ten(under: &str) -> String {
    let nine: String = (1..=9).map(|n| format!("{n}. i\n")).collect();
    format!("{nine}{under}10. j\n    - k\n")
}

#[test]
fn a_number_that_changes_width_takes_what_is_under_it_along() {
    // Wider: 9 becomes 10, and its children, code, quotation and tabs go with it.
    let text = ten("   - c\n     1. d\n\n   ```\n   x\n   ```\n   > q\n\tt\nlazy\n");
    let wide = make(
        &text,
        &Change {
            at: 4..4,
            with: "\n2. ",
            adds_item: true,
        },
        None,
    );
    assert!(
        wide.ends_with(
            "10. i\n    - c\n      1. d\n\n    ```\n    x\n    ```\n    > q\n     t\nlazy\n\
             11. j\n    - k\n"
        ),
        "{wide:?}"
    );
    // Narrower: 10 becomes 9.
    let narrow = make(
        &ten(""),
        &Change {
            at: 0..5,
            with: "",
            adds_item: false,
        },
        None,
    );
    assert!(narrow.ends_with("8. i\n9. j\n   - k\n"), "{narrow:?}");
    // The new item is the one that grew, and it has the children now.
    assert!(enter(&ten("   - c\n").replacen("9. i", "9. i|", 1))
        .ends_with("9. i\n10. \n    - c\n11. j\n    - k\n"));
    // Two levels growing at once, in a quotation.
    let inner: String = (1..=9).map(|n| format!(">    {n}. x\n")).collect();
    let text = format!("> 9. a|\n{inner}>       - y\n> 10. b\n");
    let grown = enter(&text);
    assert!(
        grown.starts_with("> 9. a\n> 10. \n>     1. x\n")
            && grown.ends_with(">     9. x\n>        - y\n> 11. b\n"),
        "{grown:?}"
    );
}

#[test]
fn a_number_is_never_grown_past_what_is_a_marker() {
    let text = "999999998. a|\n999999999. b";
    assert_eq!(enter(text), "999999998. a\n999999999. \n999999999. b");
}

#[test]
fn text_that_only_looks_like_a_list_is_left_alone() {
    let code = "```\n1. a|\n2. b\n```";
    assert_eq!(enter(code), "```\n1. a\n2. \n2. b\n```");
}

/// A deletion that finishes an item whose marker went before it.
#[test]
fn an_item_taken_apart_first_still_leaves_a_gap_to_close() {
    let join = |text: &str, at: Range<usize>, line, marker: &str| {
        make(
            text,
            &Change {
                at,
                with: "",
                adds_item: false,
            },
            Some(&TakenApart {
                line,
                was: format!("{marker}x"),
            }),
        )
    };
    assert_eq!(join("1. a\n\n3. c", 4..5, 1, "2. "), "1. a\n2. c");
    assert_eq!(join("1. a\nb\n3. c", 4..5, 1, "2. "), "1. ab\n2. c");
    assert_eq!(join("\n2. b\n3. c", 0..1, 0, "1. "), "1. b\n2. c");
    assert_eq!(join("1. a\r\n\r\n3. c", 4..6, 1, "2. "), "1. a\r\n2. c");
    // What parted two lists, taken apart the same way.
    let parted = |text: &str, at: Range<usize>, was: &str| {
        let apart = TakenApart {
            line: 2,
            was: was.to_string(),
        };
        let change = Change {
            at,
            with: "",
            adds_item: false,
        };
        make(text, &change, Some(&apart))
    };
    for was in ["t", "#", "-"] {
        assert_eq!(parted("1. a\n\n\n\n1. b", 5..6, was), "1. a\n\n\n2. b");
    }
    assert_eq!(parted("1. a\n\n\n\n1. b", 5..6, "   t"), "1. a\n\n\n1. b");
    // Without that record the blank line was only a blank line.
    assert_eq!(delete("1. a|\n|\n3. c"), "1. a\n3. c");
}

#[test]
fn a_marker_counts_as_lost_only_when_no_item_is_left() {
    for (was, now, want) in [
        ("2. b", "", Some("2. x")),
        ("2. b", "b", Some("2. x")),
        ("  > 2. b", "", None),
        ("> 12) b", "> 12", Some("> 12) x")),
        ("   2. ", "   2.", Some("   2. x")),
        // Retyped, or turned into another kind of item.
        ("12. b", "1. b", None),
        ("2. b", "- b", None),
        ("- b", "", None),
    ] {
        assert_eq!(lost_marker(was, now).as_deref(), want, "{was:?} {now:?}");
    }
}

#[test]
fn only_what_ends_every_list_is_said_to() {
    for (line, below_blank, want) in [
        ("text", true, true),
        ("text", false, false),
        ("> text", true, true),
        ("## H", true, true),
        // It may be inside an HTML block, or text.
        ("## H", false, false),
        ("#1234 is the ticket", false, false),
        ("", true, false),
        (">", true, false),
        ("  text", true, false),
        ("2. a", true, false),
        ("2.", true, false),
        ("-", true, false),
        ("> * a", true, false),
    ] {
        assert_eq!(stands_outside_lists(line, below_blank), want, "{line:?}");
    }
}

/// A numbered list as a tree, written out with every level counting from 1.
#[derive(Clone, Default)]
struct Node {
    name: usize,
    under: Vec<Node>,
}

fn write_out(list: &[Node], prefix: &str, out: &mut Vec<String>) {
    for (i, node) in list.iter().enumerate() {
        let marker = format!("{}. ", i + 1);
        let name = match node.name {
            0 => String::new(),
            n => format!("item {n}"),
        };
        out.push(format!("{prefix}{marker}{name}"));
        let deeper = format!("{prefix}{}", " ".repeat(marker.len()));
        write_out(&node.under, &deeper, out);
    }
}

fn written(list: &[Node], prefix: &str) -> String {
    let mut lines = Vec::new();
    write_out(list, prefix, &mut lines);
    lines.join("\n")
}

fn size(node: &Node) -> usize {
    1 + node.under.iter().map(size).sum::<usize>()
}

/// Do `change` to the list holding the node on line `line`, at that node's index.
fn at_line(list: &mut Vec<Node>, mut line: usize, change: &dyn Fn(&mut Vec<Node>, usize)) {
    for i in 0..list.len() {
        let lines = size(&list[i]);
        if line == 0 {
            return change(list, i);
        }
        if line < lines {
            return at_line(&mut list[i].under, line - 1, change);
        }
        line -= lines;
    }
}

/// Whatever the tree, adding an item anywhere and deleting any branch leave exactly the
/// text the changed tree would be written as.
#[test]
fn any_tree_still_counts_after_any_item_joins_or_leaves() {
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut roll = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for round in 0..400 {
        let mut tree = vec![Node {
            name: 1,
            under: Vec::new(),
        }];
        for name in 2..=(4 + roll(40)) {
            let total: usize = tree.iter().map(size).sum();
            let (line, nested) = (roll(total), roll(4) == 0);
            at_line(&mut tree, line, &|list, i| {
                let node = Node {
                    name,
                    under: Vec::new(),
                };
                if nested {
                    list[i].under.push(node);
                } else {
                    list.insert(i + 1, node);
                }
            });
        }
        let prefix = ["", "> ", "> > "][round % 3];
        let text = written(&tree, prefix);
        let lines: Vec<&str> = text.split('\n').collect();
        let line = roll(lines.len());

        let mut added = tree.clone();
        at_line(&mut added, line, &|list, i| {
            let under = std::mem::take(&mut list[i].under);
            list.insert(i + 1, Node { name: 0, under });
        });
        let mut marked = lines.clone();
        let caret = format!("{}|", lines[line]);
        marked[line] = &caret;
        assert_eq!(enter(&marked.join("\n")), written(&added, prefix), "{text}");

        let mut rest = tree.clone();
        let branch = std::cell::Cell::new(0);
        at_line(&mut rest, line, &|list, i| {
            branch.set(size(&list.remove(i)))
        });
        let mut kept = lines.clone();
        kept.drain(line..line + branch.get());
        let start = lines[..line].iter().map(|l| l.len() + 1).sum::<usize>();
        let gone: usize = lines[line..line + branch.get()]
            .iter()
            .map(|l| l.len() + 1)
            .sum();
        let deleted = make(
            &format!("{text}\n"),
            &Change {
                at: start..start + gone,
                with: "",
                adds_item: false,
            },
            None,
        );
        let want = written(&rest, prefix);
        assert_eq!(
            deleted.trim_end_matches('\n'),
            want,
            "line {line} of\n{text}"
        );
    }
}

/// The cases that were reported: the second number went in beside the first.
#[test]
fn items_indented_further_than_they_need_be_still_count() {
    for (text, want) in [
        (
            "1. a\n    1. x|\n    2. y\n2. b",
            "1. a\n    1. x\n    2. \n    3. y\n2. b",
        ),
        (" 1. a|\n 2. b", " 1. a\n 2. \n 3. b"),
        ("   1. a|\n   2. b", "   1. a\n   2. \n   3. b"),
        (
            "1. a\n\t1. x|\n\t2. y\n2. b",
            "1. a\n\t1. x\n\t2. \n\t3. y\n2. b",
        ),
        (">  1. a|\n>  2. b", ">  1. a\n>  2. \n>  3. b"),
    ] {
        assert_eq!(enter(text), want, "{text}");
    }
    assert_eq!(
        delete("1. a\n    1. x\n|    2. y\n|    3. z\n2. b"),
        "1. a\n    1. x\n    2. z\n2. b"
    );
    assert_eq!(delete(" 1. a\n| 2. b\n| 3. c"), " 1. a\n 2. c");
}

/// A tab reaches a column, not a width: a number that grows beside one may move nothing.
#[test]
fn tabs_hold_their_columns() {
    for (text, want) in [
        (
            "8. a|\n9. b\n\t- x\n",
            "8. a\n9. \n10. b\n\t- x\n".to_string(),
        ),
        (
            "8. a|\n9.\tb\n\n\tmore",
            "8. a\n9. \n10.\tb\n\n\tmore".to_string(),
        ),
        (
            "8. a|\n9.\tb\n\n\t```\n\t\tcode\n\t```",
            "8. a\n9. \n10.\tb\n\n\t```\n\t\tcode\n\t```".to_string(),
        ),
    ] {
        assert_eq!(enter(text), want, "{text}");
    }
}

/// The last guard on the text: no number where one was expected, no change at all.
#[test]
fn a_number_that_is_not_where_it_should_be_changes_nothing() {
    for text in ["  1. a", "x1. a", "1 . a", "12 a"] {
        let reading = Reading {
            items: vec![Item {
                range: 0..text.len(),
                list: 0,
                numbered: true,
                depth: 1,
            }],
            code: Vec::new(),
            shape: String::new(),
        };
        let numbers = [(&reading.items[0], 7)];
        assert_eq!(
            respell(text, &reading, &numbers, Tabs::Stay, Gap::Space),
            None,
            "{text}"
        );
    }
}

/// Spaces inside a line are its text's, whatever column they are at.
#[test]
fn a_line_that_continues_a_paragraph_keeps_its_spaces() {
    assert_eq!(
        enter("  8. a|\n  9. b\ngo      on"),
        "  8. a\n  9. \n  10. b\ngo      on"
    );
    assert_eq!(
        delete("8. a\n|9. b\n|  10. c\n12.   d"),
        "8. a\n  9. c\n10.   d"
    );
}

/// `10.` made `9.` reaches one column less, and what stood just outside it still does.
#[test]
fn a_narrower_number_takes_in_nothing_new() {
    assert_eq!(
        delete("8. a\n|9. b\n|10. c\n   11. d\n       - under d\n   12. e"),
        "8. a\n9. c\n  10. d\n      - under d\n   11. e"
    );
    assert_eq!(
        delete("8. a\n|9. b\n|10. c\n\n   After."),
        "8. a\n9. c\n\n  After."
    );
}

/// A line that only looks like an item, above the edit, is not in any list and must not
/// keep one from being counted.
#[test]
fn number_like_lines_above_do_not_stop_the_count() {
    for (text, want) in [
        (
            "1. Run:\n   ```\n   2. foo\n   ```\n2. b|\n3. c",
            "1. Run:\n   ```\n   2. foo\n   ```\n2. b\n3. \n4. c",
        ),
        (
            "It was\n1984. And so on.\n\n1. a|\n2. b",
            "It was\n1984. And so on.\n\n1. a\n2. \n3. b",
        ),
        (
            "1. It was\n   1984. And so on.\n2. b|\n3. c",
            "1. It was\n   1984. And so on.\n2. b\n3. \n4. c",
        ),
        (
            "```\n2. foo\n```\n1. a|\n2. b",
            "```\n2. foo\n```\n1. a\n2. \n3. b",
        ),
        (
            "> It was\n> 1984. And so on.\n\n1. a|\n2. b",
            "> It was\n> 1984. And so on.\n\n1. a\n2. \n3. b",
        ),
        // The number of an item grows, and with it the indentation of what is under it.
        (
            "9. Run:\n   ```\n   2. foo\n   ```\n9. b|\n9. c",
            "9. Run:\n   ```\n   2. foo\n   ```\n10. b\n11. \n12. c",
        ),
    ] {
        assert_eq!(enter(text), want, "{text}");
    }
    assert_eq!(
        delete("1. Run:\n   ```\n   2. foo\n   ```\n|2. b\n|3. c"),
        "1. Run:\n   ```\n   2. foo\n   ```\n2. c"
    );
}

/// Text that looks like an item to Enter and is none to the preview still counts on.
#[test]
fn a_number_in_a_paragraph_is_continued_as_it_was_asked_for() {
    assert_eq!(enter("My steps:\n2. foo|"), "My steps:\n2. foo\n3. ");
    assert_eq!(
        enter("1. a\n   2. foo|\n2. b"),
        "1. a\n   2. foo\n   3. \n2. b"
    );
    // The list below is none of its business.
    for (text, want) in [
        (
            "It was in\n1984. And then|\n\n1. first\n2. second",
            "It was in\n1984. And then\n1985. \n\n1. first\n2. second",
        ),
        (
            "My steps:\n2. foo|\n1. bar\n2. baz",
            "My steps:\n2. foo\n3. \n1. bar\n2. baz",
        ),
        (
            "1. a\n   It was\n   7. b|\n2. c\n9. d",
            "1. a\n   It was\n   7. b\n   8. \n2. c\n9. d",
        ),
    ] {
        assert_eq!(enter(text), want);
    }
}

/// Nor may one hold it up: the items on one line look at the lines below them together.
/// Judged by work counted, not time: each with its own look is eight thousand times eight
/// thousand.
#[test]
fn many_markers_above_many_lines_look_at_them_once() {
    const PER_BYTE: usize = 5;
    for n in [1000, 8000] {
        let text = format!(
            "1. x|\n9. y\n10. a\n   {}z\n{}",
            "1. ".repeat(n),
            "\n".repeat(n)
        );
        let (entered, _) = htmlmark::work::within(PER_BYTE * text.len(), || enter(&text));
        assert!(entered.contains("\n4. a\n"));
    }
}

/// The same where the lines below are far enough in to be held by every item on the line,
/// which all move them: by another line of items, or by many indented lines.
#[test]
fn many_markers_move_deeply_indented_lines_once_each() {
    const PER_BYTE: usize = 3;
    for n in [500, 4000] {
        let markers = "1. ".repeat(n);
        let indent = " ".repeat(markers.len());
        for below in [
            format!("{indent}{markers}b"),
            format!("{indent}t\n").repeat(20),
        ] {
            let text = format!("8. x|\n9. {markers}a\n{below}");
            let (entered, _) = htmlmark::work::within(PER_BYTE * text.len(), || enter(&text));
            // `9.` is one column wider as `10.`, and all under it moves one with it.
            assert!(entered.contains(&format!("\n10. {markers}a\n {indent}")));
        }
    }
}

/// Two items on a line that moves left take what is under them along once, not once each.
#[test]
fn items_that_share_a_line_move_what_is_under_them_once() {
    assert_eq!(
        delete("8. a\n|9. b\n|10. c\n   11. - d\n         - x"),
        "8. a\n9. c\n  10. - d\n        - x"
    );
}

/// The parser and the editor do not agree on a lone carriage return.
#[test]
fn a_carriage_return_in_a_paste_stops_nothing() {
    let done = paste("1. a\n2. b\n|", "\r1.\n1.");
    assert_eq!(
        but_for_digits(&done),
        but_for_digits("1. a\n2. b\n\r1.\n1.")
    );
}

/// Changes out of order, over each other, inside a character or past the end are no plan.
#[test]
fn only_changes_in_order_are_made() {
    let text = "1. é";
    let is = |ats: &[(usize, usize)]| {
        let splices: Vec<_> = (ats.iter())
            .map(|&(start, end)| (start..end, String::new()))
            .collect();
        are_in_order(text, &splices)
    };
    assert!(is(&[]) && is(&[(0, 1), (1, 3), (5, 5)]));
    for ats in [
        &[(0, 2), (1, 3)][..],
        &[(2, 3), (0, 1)],
        &[(0, 4)],
        &[(4, 5)],
        &[(3, 6)],
        &[(2, 1)],
    ] {
        assert!(!is(ats), "{ats:?}");
    }
}

/// `text` without all that a renumbering may change anywhere.
fn but_for_digits(text: &str) -> String {
    let keeps = |c: &char| !(c.is_ascii_digit() || matches!(c, ' ' | '\t'));
    text.chars().filter(keeps).collect()
}

/// No document may stop the program, whatever is written in it.
#[test]
fn a_number_of_any_length_is_only_text() {
    for digits in [9, 10, 20, 70_000] {
        let long = "7".repeat(digits);
        assert_eq!(
            enter(&format!("text\n{long}. c\n\n1. a|\n2. b")),
            format!("text\n{long}. c\n\n1. a\n2. \n3. b"),
            "{digits} digits above"
        );
        if digits > 9 {
            assert_eq!(
                enter(&format!("1. a|\n2. b\n\n{long}. c")),
                format!("1. a\n2. \n3. b\n\n{long}. c"),
                "{digits} digits below"
            );
        }
    }
}

/// The work grows with the text, however many markers share a line.
#[test]
fn many_markers_on_one_line_take_no_longer_than_as_many_lines() {
    let took = |markers: usize| {
        let text = format!("{}a|\n2. b", "1. ".repeat(markers));
        let start = std::time::Instant::now();
        enter(&text);
        start.elapsed()
    };
    took(1_000);
    let (few, many) = (took(1_000), took(8_000));
    // Eight times the text: 64 times the work, were it done over for every marker.
    assert!(many < few * 30, "{few:?}, then {many:?}");
}

/// A line that starts with `#` ends a list only as a heading does, under a blank line: any
/// other may be text, or inside an HTML block.
#[test]
fn only_a_line_that_can_start_a_block_stands_outside_a_list() {
    let outside = |text: &str| outside_lists(text, true).collect::<Vec<_>>();
    assert_eq!(outside("1. a\n#1234 is the ticket\n2. b\n"), []);
    assert_eq!(outside("1. a\n\n# H\n\n1. b\n"), [6]);
    assert_eq!(outside("<div>\n# x\n1. a\n2. b\n</div>\n"), [0]);
}

/// The preview reads a tab after a marker as one space, but not where the text before the
/// tabs are read that way has it in a code block: there it goes to a column. A wider number
/// can turn either into the other. Every list is still counted, and every item and block
/// stays what it was and where it was.
#[test]
fn a_tab_after_a_marker_still_lets_the_list_be_counted() {
    for (text, want) in [
        // Two fences in a row, the second of which the first widened number would undo.
        (
            "  7.\ta\n\t 1. b\n  \t 2. c\n   \t   3. [ ] d\n\t  \t4.   e|\n\t\t5. f\n \t 6. g\n \
             \t  7. [ ] h\n \t\t ```\n\t   8.   [ ] i\n\t 9.\t[ ] j\n\t\t```",
            "  7.\ta\n\t 1. b\n  \t 2. c\n   \t   3. [ ] d\n\t  \t4.   e\n\t  \t5. \n\t\t6. f\n \t 7. g\n \
             \t  8. [ ] h\n \t\t ```\n\t   9.   [ ] i\n\t 10.\t[ ] j\n\t        ```",
        ),
        // Tabs that are read as spaces until the numbers grow.
        (
            " 6. a|\n  7. b\n   8. c\n 9.\td\n\n \t  4.\te\n \t   \t ```",
            " 6. a\n 7. \n  8. b\n   9. c\n 10. d\n\n       4. e\n          ```",
        ),
        // A line that only goes on with a paragraph moves as the text of its item would.
        (
            "   99.\ta\n\n\t   7. b|\n \t\t 8. c\n   \t\t9.\td\n   \t\t   1984. e",
            "   99.\ta\n\n\t   7. b\n\t   8. \n \t\t 9. c\n   \t\t10.\td\n   \t\t    1984. e",
        ),
        // Spaces are made of the tab after a marker, as wide as it reads.
        (
            "  97.\titem 1\n\t\t 1. item 2\n \t  2. [ ] item 5\n \t \t3. item 8\n \t \t 1984. decoy\n \
             \t   5. item 17\n\t  \t6.    item 12\n  \t\t 7. [ ] item 13|\n  \t\t\t```\n  \t  8. item 22\n   \
             \t\t9. item 9\n    \t\t3.\titem 20\n    \t\t   1984. decoy",
            "  97.\titem 1\n\t\t 1. item 2\n \t  2. [ ] item 5\n \t \t3. item 8\n \t \t 4. decoy\n \
             \t   5. item 17\n\t  \t6.    item 12\n  \t\t 7. [ ] item 13\n  \t\t 8. [ ] \n  \t\t\t```\n  \
             \t  9. item 22\n   \t\t10. item 9\n    \t\t3.\titem 20\n    \t\t   1984. decoy",
        ),
        // In a quotation, the tabs in what indents code are read as spaces until then.
        (
            "> 98. a|\n> 99. b\n>\n>  \t   \t  c",
            "> 98. a\n> 99. \n> 100. b\n>\n>          c",
        ),
    ] {
        assert_eq!(enter(text), want, "{text:?}");
    }
}

/// The preview's reading is what is counted: a number is read as `1` only where it opens
/// an item that its own number would not, so a line of text stays text, and tabs are read as
/// they will be.
#[test]
fn a_list_is_counted_as_the_text_will_be_read() {
    for (text, want) in [
        // Code behind tabs on a marker's own line, under a number that loses a digit.
        (
            "9. 1.\n\t\t5. a|\n\t\t6. b\n\t\t49.\t   \t\tc",
            "9. 1.\n\t\t5. a\n\t\t6. \n\t\t7. b\n\t\t8.     \tc",
        ),
        // A fence that goes on with a paragraph is not one an item opens.
        (
            "  97.\ta\n\t\t- a|\n\t\t  4. ```\n\t  4.\ta\n\n\t\t 3.",
            "  97.\ta\n\t\t- a\n\t\t- \n\t\t  4. ```\n\t  4.\ta\n\n\t\t 3.",
        ),
        // With one space after the neighbour's number, the last line would be an item
        // beside the new one.
        (
            "> 99.  item 1|\n>  \t  \t - item 2\n>  \t\t 1984. decoy",
            "> 99.  item 1\n> 100. \n>  \t  \t - item 2\n>  \t\t 1984. decoy",
        ),
        // Fences under items indented with tabs.
        (
            "   9.\titem 1\n \t   1. item 7\n\t\t 2.    item 13|\n\t\t\t   ```\n\t  3.\titem 11\n\t\t ```\n       4.    item 8",
            "   9.\titem 1\n \t   1. item 7\n\t\t 2.    item 13\n\t\t 3. \n\t\t\t   ```\n\t  4.\titem 11\n\t\t ```\n       5.    item 8",
        ),
        (
            "  102.\titem 4\n\t   1. item 6\n \t  \t 2. item 13|\n\t \t  3.  item 10\n\t \t\t  ```\n  \t   4.\titem 9\n  \t\t  1. item 16",
            "  102.\titem 4\n\t   1. item 6\n \t  \t 2. item 13\n \t  \t 3. \n\t \t  4.  item 10\n\t \t\t  ```\n  \t   5.\titem 9\n  \t\t  1. item 16",
        ),
        (
            "   16.\t[ ] item 4\n \t   1. item 7\n\t\t 2. item 24\n\t \t 3. item 14|\n\t \t 4.    item 16\n\t \t  \t   ```\n  \t   5.\t[ ] item 20\n  \t  \t  ```\n\t\t6. item 15",
            "   16.\t[ ] item 4\n \t   1. item 7\n\t\t 2. item 24\n\t \t 3. item 14\n\t \t 4. \n\t \t 5.    item 16\n\t \t  \t   ```\n  \t   6.\t[ ] item 20\n  \t  \t  ```\n\t\t7. item 15",
        ),
    ] {
        assert_eq!(enter(text), want, "{text:?}");
    }
}

/// What indents a code block moves, and what is indented in it stays as it is written:
/// tabs in it too, and however deep the items are that hold it.
#[test]
fn code_keeps_its_own_indentation() {
    for (text, want) in [
        (
            "8. a|\n9. b\n\n\t\tcode\n",
            "8. a\n9. \n10. b\n\n         code\n",
        ),
        (
            "8. a|\n9. b\n   ```\n   \tcode\n   ```\n",
            "8. a\n9. \n10. b\n    ```\n    \tcode\n    ```\n",
        ),
        (
            "8. a|\n9. b\n   - c\n     ```\n     \t2. d\n     ```\n",
            "8. a\n9. \n10. b\n    - c\n      ```\n      \t2. d\n      ```\n",
        ),
    ] {
        let code = |text: &str| -> Vec<usize> {
            let code = Reading::of(text).code;
            code.iter().map(|code| code.len).collect()
        };
        assert_eq!(enter(text), want, "{text}");
        assert_eq!(code(&text.replace('|', "")), code(want), "{text}");
    }
}

/// The content of an item starts at its text, or a column after a marker that five or more
/// part from it.
#[test]
fn a_wide_gap_after_a_marker_moves_what_is_in_the_item() {
    for (text, want) in [
        ("8. a|\n9.   b\n    lazy", "8. a\n9. \n10.   b\n    lazy"),
        (
            "8. a|\n9.      code\n   more",
            "8. a\n9. \n10.      code\n    more",
        ),
    ] {
        assert_eq!(enter(text), want, "{text}");
    }
}
