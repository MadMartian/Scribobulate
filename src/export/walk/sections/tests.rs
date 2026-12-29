//! TDD 25.35: nothing written in or around a badly nested collapsible section is missing from
//! an export. The fixtures write every word a reader would miss as one capital letter, a
//! different one each, and nothing else in capitals.

use crate::export::walk::comments::tests::{shape_of, with_notes};
use crate::export::{doc, html, RenderOptions};

/// How a line of the corpus begins: at the edge, or in a container that is new or goes on.
const PLACES: &[&str] = &["", "- ", "  ", "> ", "> - ", "  > ", "  - ", "1. "];

/// The places every document of four parts is made of; the rest are used in those of three.
const COMMON_PLACES: usize = 3;

/// What a line of the corpus holds, `@` being its letter.
const PARTS: &[&str] = &["<details open><summary>@</summary>", "</details>", "@"];

/// Every document of `length` parts, each at any of `places`.
fn documents(length: u32, places: &[&str]) -> Vec<String> {
    let lines: Vec<(&str, &str)> = places
        .iter()
        .flat_map(|place| PARTS.iter().map(move |part| (*place, *part)))
        .collect();
    (0..lines.len().pow(length))
        .map(|mut n| {
            let mut letters = 'A'..='Z';
            let mut md = String::new();
            for _ in 0..length {
                let (place, part) = lines[n % lines.len()];
                n /= lines.len();
                let is_same_quote = place.starts_with('>')
                    && md.lines().last().is_some_and(|line| line.starts_with('>'));
                md.push_str(if is_same_quote { ">\n" } else { "\n" });
                md.push_str(place);
                let letter = letters.next().expect("a short document");
                md.push_str(&part.replace('@', &letter.to_string()));
                md.push('\n');
            }
            md
        })
        .collect()
}

/// Section tags opened, closed, left out and repeated, at every place in and out of a list, a
/// quote and each other.
pub(crate) fn corpus() -> Vec<String> {
    let mut all = documents(3, PLACES);
    all.extend(documents(4, &PLACES[..COMMON_PLACES]));
    all
}

/// The capital letters of `text`, in order.
pub(crate) fn capitals(text: &str) -> String {
    text.chars().filter(char::is_ascii_uppercase).collect()
}

/// The words of an HTML page or fragment, without its tags.
fn words(html: &str) -> String {
    html.split('<')
        .filter_map(|piece| piece.split_once('>'))
        .map(|(_, text)| text)
        .collect()
}

/// What the shared model holds, as the clipboard and both exports write it.
pub(crate) fn exported(md: &str) -> String {
    let model = doc::build(md, &RenderOptions::default());
    words(&html::fragment(&model))
}

fn report(failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{} documents, the first of them:\n{}",
        failures.len(),
        failures[..failures.len().min(8)].join("\n")
    );
}

/// TDD 2.26s: the HTML export and the rich-text copy of each malformed section label.
#[test]
fn every_word_of_a_malformed_section_label_is_exported_and_copied() {
    use crate::renderer::disclosure::malformed::{wrong, CASES};

    let failures: Vec<String> = CASES
        .iter()
        .flat_map(|case| {
            let copied = crate::htmlclip::copied(case.md).unwrap_or_default();
            [("export", exported(case.md)), ("copy", words(&copied))]
                .into_iter()
                .filter_map(|(sink, page)| {
                    wrong(&format!("{}, {sink}", case.name), &page, case.words)
                })
        })
        .collect();
    report(&failures);
}

#[test]
fn every_word_around_a_badly_nested_section_is_exported_once_and_in_order() {
    let failures: Vec<String> = corpus()
        .iter()
        .filter_map(|md| {
            let (want, got) = (capitals(md), capitals(&exported(md)));
            (got != want).then(|| format!("{got} for {want} in {md:?}"))
        })
        .collect();
    report(&failures);
}

/// Each way a section and its surroundings fail to nest, and the page it makes.
pub(in crate::export) const NESTINGS: &[(&str, &str)] = &[
    // Opened in a container and closed beyond it: it ends with the container.
    (
        "- A\n- B\n\n  <details>\n  <summary>C</summary>\n\n  D\n\n</details>\n\nE\n",
        "list[{p<A>} {p<B> details<C>{p<D>}}] p<E>",
    ),
    (
        "1. A\n\n   <details>\n   <summary>B</summary>\n\n2. C\n\n</details>\n\nD\n",
        "list1[{p<A> details<B>{}} {p<C>}] p<D>",
    ),
    (
        "- [x] A\n\n  <details>\n  <summary>B</summary>\n\nC\n\n</details>\n\nD\n",
        "list[x{p<A> details<B>{}}] p<C> p<D>",
    ),
    (
        "- A\n  - B\n\n    <details>\n    <summary>C</summary>\n\n    D\n\n  E\n\n  </details>\n\n  F\n",
        "list[{p<A> list[{p<B> details<C>{p<D>}}] p<E> p<F>}]",
    ),
    (
        "> A\n>\n> <details>\n> <summary>B</summary>\n>\n> C\n\nD\n\n</details>\n\nE\n",
        "quote{p<A> details<B>{p<C>}} p<D> p<E>",
    ),
    // Two at once, and the tags of both still to come.
    (
        "- <details>\n  <summary>A</summary>\n\n  <details>\n  <summary>B</summary>\n\n  C\n\n</details>\n\nD\n\n</details>\n\nE\n",
        "list[{details<A>{details<B>{p<C>}}}] p<D> p<E>",
    ),
    // The tag of one its container ended does not close the one around it.
    (
        "<details>\n<summary>A</summary>\n\n- <details>\n  <summary>B</summary>\n\n  C\n\n</details>\n\nD\n\n</details>\n\nE\n",
        "details<A>{list[{details<B>{p<C>}}] p<D>} p<E>",
    ),
    // Opened outside a container and closed in it: the container goes on after it.
    (
        "<details>\n<summary>A</summary>\n\n1. B\n2. C\n\n   </details>\n\n   D\n\n3. E\n\nF\n",
        "details<A>{list1[{p<B>} {p<C>}]} p<D> list3[{p<E>}] p<F>",
    ),
    (
        "<details>\n<summary>A</summary>\n\n- [ ] B\n\n  </details>\n- [x] C\n",
        "details<A>{list[o{p<B>}]} list[x{p<C>}]",
    ),
    (
        "<details>\n<summary>A</summary>\n\n> B\n>\n> </details>\n>\n> C\n\nD\n",
        "details<A>{quote{p<B>}} quote{p<C>} p<D>",
    ),
    (
        "<details>\n<summary>A</summary>\n\n- B\n\n  > 1. C\n  >\n  >    </details>\n  >\n  >    D\n  > 2. E\n\n  F\n- G\n",
        "details<A>{list[{p<B> quote{list1[{p<C>}]}}]} quote{p<D> list2[{p<E>}]} p<F> list[{p<G>}]",
    ),
    // A container with nothing in it yet is not in the section at all, and keeps its number.
    (
        "<details>\n<summary>A</summary>\n\n5. </details>\n\nB\n",
        "details<A>{} list5[{}] p<B>",
    ),
    (
        "<details>\n<summary>A</summary>\n\n> </details>\n>\n> B\n",
        "details<A>{} quote{p<B>}",
    ),
    // Two closed in one item, the outer one's list split twice.
    (
        "<details>\n<summary>A</summary>\n\n<details>\n<summary>B</summary>\n\n- C\n\n  </details>\n\n  D\n\n  </details>\n\n  E\n- F\n",
        "details<A>{details<B>{list[{p<C>}]} p<D>} p<E> list[{p<F>}]",
    ),
    // Never closed: its label is a line, and nothing is grouped.
    (
        "- A\n\n  <details>\n  <summary>B</summary>\n\n  C\n\nD\n",
        "list[{p<A> p<B> p<C>}] p<D>",
    ),
    (
        "> <details>\n> <summary>A</summary>\n>\n> - B\n\nC\n",
        "quote{p<A> list[{p<B>}]} p<C>",
    ),
    // One tag for two: the innermost is closed, whatever it is in.
    (
        "<details>\n<summary>A</summary>\n\n- <details>\n  <summary>B</summary>\n\n  C\n\n</details>\n\nD\n",
        "p<A> list[{details<B>{p<C>}}] p<D>",
    ),
    // A closing tag with no section.
    ("- A\n\n  </details>\n\n  B\n\n</details>\n\nC\n", "list[{p<A> p<B>}] p<C>"),
    ("> </details>\n>\n> A\n", "quote{p<A>}"),
    // A label is the first there is, and words where it is another's or no one's.
    (
        "<details>\n<summary>A</summary>\n<summary>B</summary>\n\nC\n\n</details>\n",
        "details<A>{p<B> p<C>}",
    ),
    (
        "<details>\n<summary>A</summary>\n\n- B\n\n  <summary>C</summary>\n\n</details>\n",
        "details<A>{list[{p<B> p<C>}]}",
    ),
    ("- <summary>A</summary>\n\nB\n", "list[{p<A>}] p<B>"),
    (
        "<details>\n<summary>A</summary>\n<summary>B</summary>\n\nC\n",
        "p<A> p<B> p<C>",
    ),
];

#[test]
fn a_badly_nested_section_and_its_container_each_keep_their_content() {
    let failures: Vec<String> = NESTINGS
        .iter()
        .filter_map(|(md, want)| {
            let got = shape_of(md);
            (got != *want).then(|| format!("{got}\n  for {want}\n  in {md:?}"))
        })
        .collect();
    report(&failures);
}

/// A comment in one is in it still, once, wherever it stands (TDD 25.30, 25.31).
#[test]
fn a_comment_in_a_badly_nested_section_is_in_its_place() {
    for (md, expected) in [
        (
            "- <details>\n  <summary>S</summary>\n\n  @\n\n</details>\n\nafter @\n",
            "list[{details<S>{(0)}}] p<after(1)>",
        ),
        (
            "<details>\n<summary>S</summary>\n\n1. a\n\n   @\n\n   </details>\n\n   @\n\n@\n\n2. b\n",
            "details<S>{list1[{p<a> (0)}]} (1) (2) list2[{p<b>}]",
        ),
        (
            "<details>\n<summary>S</summary>\n\n> q @\n>\n> </details>\n>\n> r\n>\n> @\n",
            "details<S>{quote{p<q(0)>}} quote{p<r> (1)}",
        ),
    ] {
        assert_eq!(shape_of(&with_notes(md)), expected, "{md:?}");
    }
}

/// What is copied is made of the same model (TDD 17.77).
#[test]
fn a_copy_of_a_badly_nested_section_is_whole() {
    for (md, _) in NESTINGS {
        let model = doc::build_for_clipboard(md).expect("within every limit");
        let copied = words(&html::fragment(&model));
        assert_eq!(capitals(&copied), capitals(md), "{md:?}");
    }
}

/// A document is untrusted, and can hold any number of sections whose tags are apart.
#[test]
fn the_cost_of_badly_nested_sections_is_linear() {
    const SPAN: u32 = 8;
    const SMALL: usize = 300;
    const CEILING: std::time::Duration = std::time::Duration::from_secs(20);
    let ended_early = |n: usize| {
        let opened = "- <details>\n  <summary>S</summary>\n\n  b\n\n".repeat(n);
        opened + &"</details>\n\n".repeat(n)
    };
    let split = |n: usize| {
        "<details>\n<summary>S</summary>\n\n- a\n\n  </details>\n\n  b\n\nc\n\n".repeat(n)
    };
    for document in [&ended_early as &dyn Fn(usize) -> String, &split] {
        let (small, large) = (document(SMALL), document(SMALL * SPAN as usize));
        let run = |md: &str| {
            std::hint::black_box(doc::build(md, &RenderOptions::default()));
        };
        let growth =
            crate::testtiming::matched_growth(SPAN, || run(&small), || run(&large), CEILING);
        assert!(growth.is_linear(), "{growth:?}: {:.1}", growth.ratio());
    }
}
