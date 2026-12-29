//! A badly nested collapsible section on the page and in an export (TDD 25.35): the same
//! words, in the same order.

use super::htmlordertests::{render, shown};
use crate::export::walk::sections::tests::{capitals, corpus, exported};

#[gtktest::test]
fn the_page_and_an_export_show_the_same_words_around_a_badly_nested_section() {
    let failures: Vec<String> = corpus()
        .iter()
        .filter_map(|md| {
            let page = capitals(&shown(&render(md, &[])));
            let export = capitals(&exported(md));
            (page != export).then(|| format!("page {page}, export {export}: {md:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} documents, the first of them:\n{}",
        failures.len(),
        failures[..failures.len().min(8)].join("\n")
    );
}
