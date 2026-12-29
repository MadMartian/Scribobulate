//! Section labels that are never closed, repeated or out of place (TDD 2.26s), held to
//! every surface by one list: the preview, the HTML export and rich-text copy, and the PDF.
//!
//! The words a reader would miss are the capitalised ones, each different, and nothing else
//! in a fixture is capitalised.

/// One malformed document.
pub(crate) struct Case {
    pub(crate) name: &'static str,
    pub(crate) md: &'static str,
    /// Its words, in the order the page shows them.
    pub(crate) words: &'static [&'static str],
    /// Those still on the page while its sections are closed.
    #[cfg_attr(not(feature = "gtk-integration-tests"), allow(dead_code))]
    pub(crate) closed: &'static [&'static str],
}

const fn case(
    name: &'static str,
    md: &'static str,
    words: &'static [&'static str],
    closed: &'static [&'static str],
) -> Case {
    Case {
        name,
        md,
        words,
        closed,
    }
}

pub(crate) const CASES: &[Case] = &[
    case(
        "unclosed label, spaced body",
        "<details>\n<summary>Alpha\n\nBravo\n\n</details>\n\nCharlie\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha", "Charlie"],
    ),
    case(
        "unclosed label, one block",
        "<details>\n<summary>Alpha\nBravo\n</details>\n\nCharlie\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha", "Bravo", "Charlie"],
    ),
    case(
        "text below the section an unclosed label is in",
        "<details><summary>Alpha</details>\nBravo\n",
        &["Alpha", "Bravo"],
        &["Alpha", "Bravo"],
    ),
    case(
        "unclosed label of an unclosed section",
        "<details>\n<summary>Alpha\n\nBravo\n",
        &["Alpha", "Bravo"],
        &["Alpha", "Bravo"],
    ),
    case(
        "unclosed label with no section",
        "<summary>Alpha\nBravo\n\nCharlie\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha", "Bravo", "Charlie"],
    ),
    case(
        "label with no section",
        "<summary>Alpha</summary>\n\nBravo\n",
        &["Alpha", "Bravo"],
        &["Alpha", "Bravo"],
    ),
    case(
        "second label beside the first",
        "<details>\n<summary>Alpha</summary>\n<summary>Bravo</summary>\n\nCharlie\n\n</details>\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha"],
    ),
    case(
        "second label in a later block",
        "<details>\n<summary>Alpha</summary>\n\n<summary>Bravo</summary>\n\nCharlie\n\n</details>\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha"],
    ),
    case(
        "second label, unclosed",
        "<details>\n<summary>Alpha</summary>\n<summary>Bravo\n\nCharlie\n\n</details>\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha"],
    ),
    case(
        "first label unclosed, second after it",
        "<details>\n<summary>Alpha\n<summary>Bravo</summary>\n\nCharlie\n\n</details>\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha"],
    ),
    case(
        "label below the section's end",
        "<details>\n<summary>Alpha</summary>\n\nBravo\n\n</details>\n<summary>Charlie</summary>\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha", "Charlie"],
    ),
    case(
        "label in a block of its own below the section's tag",
        "<details>\n\n<summary>Alpha</summary>\n\nBravo\n\n</details>\n",
        &["Alpha", "Bravo"],
        &["Alpha"],
    ),
    case(
        "half-typed closing tag of a label",
        "<details>\n<summary>Alpha</summ\n\nBravo\n\n</details>\n\nCharlie\n",
        &["Alpha", "Bravo", "Charlie"],
        &["Alpha", "Charlie"],
    ),
];

/// What of `case`'s words is wrong in `page`, each being there once and in order.
pub(crate) fn wrong(case: &str, page: &str, words: &[&str]) -> Option<String> {
    let found: Vec<usize> = words.iter().filter_map(|w| page.find(w)).collect();
    let is_once = words.iter().all(|w| page.matches(w).count() == 1);
    (!is_once || found.len() != words.len() || !found.is_sorted())
        .then(|| format!("{case}: {words:?} in {page:?}"))
}
