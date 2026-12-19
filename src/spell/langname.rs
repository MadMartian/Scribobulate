//! What the Language menu calls a dictionary: the language's English name beside its tag.
//!
//! GLib has no language names, and the tag alone (`cy`) tells most readers nothing. A
//! language missing from the table is listed by its tag, which is always correct.

#[rustfmt::skip]
const NAMES: &[(&str, &str)] = &[
    ("af", "Afrikaans"), ("an", "Aragonese"), ("ar", "Arabic"), ("as", "Assamese"),
    ("be", "Belarusian"), ("bg", "Bulgarian"), ("bn", "Bengali"), ("bo", "Tibetan"),
    ("br", "Breton"), ("bs", "Bosnian"), ("ca", "Catalan"), ("cs", "Czech"),
    ("cy", "Welsh"), ("da", "Danish"), ("de", "German"), ("el", "Greek"),
    ("en", "English"), ("eo", "Esperanto"), ("es", "Spanish"), ("et", "Estonian"),
    ("eu", "Basque"), ("fa", "Persian"), ("fi", "Finnish"), ("fo", "Faroese"),
    ("fr", "French"), ("fy", "Frisian"), ("ga", "Irish"), ("gd", "Scottish Gaelic"),
    ("gl", "Galician"), ("gu", "Gujarati"), ("he", "Hebrew"), ("hi", "Hindi"),
    ("hr", "Croatian"), ("hu", "Hungarian"), ("hy", "Armenian"), ("ia", "Interlingua"),
    ("id", "Indonesian"), ("is", "Icelandic"), ("it", "Italian"), ("ka", "Georgian"),
    ("kk", "Kazakh"), ("kn", "Kannada"), ("ko", "Korean"), ("ku", "Kurdish"),
    ("la", "Latin"), ("lb", "Luxembourgish"), ("lo", "Lao"), ("lt", "Lithuanian"),
    ("lv", "Latvian"), ("mk", "Macedonian"), ("ml", "Malayalam"), ("mn", "Mongolian"),
    ("mr", "Marathi"), ("ms", "Malay"), ("mt", "Maltese"), ("nb", "Norwegian Bokmål"),
    ("ne", "Nepali"), ("nl", "Dutch"), ("nn", "Norwegian Nynorsk"), ("no", "Norwegian"),
    ("oc", "Occitan"), ("or", "Odia"), ("pa", "Punjabi"), ("pl", "Polish"),
    ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"), ("sa", "Sanskrit"),
    ("si", "Sinhala"), ("sk", "Slovak"), ("sl", "Slovenian"), ("sq", "Albanian"),
    ("sr", "Serbian"), ("sv", "Swedish"), ("sw", "Swahili"), ("ta", "Tamil"),
    ("te", "Telugu"), ("th", "Thai"), ("tl", "Tagalog"), ("tr", "Turkish"),
    ("uk", "Ukrainian"), ("ur", "Urdu"), ("uz", "Uzbek"), ("vi", "Vietnamese"),
    ("zu", "Zulu"),
];

/// `en_GB` as `English (en_GB)`; a tag of an unlisted language as itself.
pub(crate) fn display(tag: &str) -> String {
    let language = tag.split('_').next().unwrap_or(tag);
    match NAMES.iter().find(|(code, _)| *code == language) {
        Some((_, name)) => format!("{name} ({tag})"),
        None => tag.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::display;

    #[test]
    fn a_language_is_named_with_its_tag_and_an_unlisted_one_by_its_tag() {
        assert_eq!(display("en_GB"), "English (en_GB)");
        assert_eq!(display("cy"), "Welsh (cy)");
        assert_eq!(display("xx_YY"), "xx_YY");
    }
}
