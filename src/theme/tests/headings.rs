//! Heading keys: the ink, the face, the rule and the band — each stated bare for
//! every level or narrowed to one (TDD 18.21/18.22/18.25/18.32).

use super::super::keys;
use super::super::value::*;
use super::super::*;

/// A theme can colour its headings; omitted, `heading_color` stays `None` so
/// headings inherit the body foreground (the default). Sepia opts in with a
/// true-black heading ink, distinct from its near-black body text.
#[test]
fn heading_color_is_opt_in() {
    assert!(Themes::builtin().resolve(SYSTEM_ID).heading_color.is_none());
    let sep = Themes::builtin().resolve("sepia");
    assert_eq!(
        crate::palette::to_hex_opaque(sep.heading_color.expect("sepia sets it")),
        "#141414"
    );
    let sw = Themes::builtin().resolve("synthwave");
    assert_eq!(
        crate::palette::to_hex_opaque(sw.heading_color.expect("synthwave sets it")),
        "#ffc21e"
    );
}

/// A theme can give its headings a distinct FONT; omitted, `heading_font` is `None`
/// so headings use the body font. When set it is sanitised + generic-terminated.
#[test]
fn heading_font_is_opt_in_and_sanitised() {
    assert!(Themes::builtin().resolve(SYSTEM_ID).heading_font.is_none());
    assert!(Themes::builtin().resolve("sepia").heading_font.is_none());
    let hf = Themes::builtin()
        .resolve("synthwave")
        .heading_font
        .expect("synthwave sets it");
    assert!(hf.contains("Orbitron") && hf.ends_with("sans-serif"));
}

/// TDD 18.21 — per-level heading colour/face. Three claims in one place, because
/// they are one contract: a stated slot wins, an EMPTY or absent slot falls back to
/// the theme's singular key, and the array merges from a user file.
///
/// The merge half is not decoration, though the mechanism it guards has changed. It
/// once watched `overlay`'s hand-written per-key merge list, where an omission compiled,
/// left every built-in theme working, and silently dropped every user override (the
/// shipped `list_marker` bug, pinned below). The registry retired that list; what
/// remains is that a NARROWED spelling survives the merge and lands on its own level.
#[test]
fn per_level_heading_colour_and_face_fall_back_and_merge() {
    let themes = Themes::builtin();

    // System states neither, so every level is `None` — the tag sets no foreground
    // and headings inherit the page's `color`, exactly as before 18.21 (TDD 18.2).
    let sys = themes.resolve(SYSTEM_ID);
    assert!(sys.heading_colors.iter().all(Option::is_none));
    assert!(sys.heading_fonts.iter().all(Option::is_none));

    // A synthetic theme states h1 only; h2..h5 fall back to its singular keys.
    // Synthetic rather than a built-in theme's own content on purpose — content
    // (which theme demonstrates which key) is free to change, this contract is not.
    let mut synth = Themes::builtin();
    synth.merge_over(
        Themes::parse_compiled(
            "[themes.sepia]\nheading_color = \"#334455\"\nheading_font = \"Georgia, serif\"\n\
                 heading_color_h1 = \"#ff3caf\"\n\
                 heading_font_h1 = \"Michroma, sans-serif\"\n",
        )
        .unwrap(),
    );
    let t = synth.resolve("sepia");
    assert_eq!(
        crate::palette::to_hex_opaque(t.heading_colors[0].expect("h1 is stated")),
        "#ff3caf"
    );
    let base = crate::palette::to_hex_opaque(t.heading_color.expect("theme sets one"));
    for level in 1..5 {
        assert_eq!(
            crate::palette::to_hex_opaque(t.heading_colors[level].expect("falls back")),
            base,
            "h{} did not fall back to heading_color",
            level + 1
        );
    }
    assert!(t.heading_fonts[0]
        .as_ref()
        .expect("h1 face is stated")
        .as_str()
        .starts_with("\"Michroma\""));
    for level in 1..5 {
        assert_eq!(
            t.heading_fonts[level].as_ref().map(|f| f.as_str()),
            t.heading_font.as_ref().map(|f| f.as_str()),
            "h{} did not fall back to heading_font",
            level + 1
        );
    }

    // A theme that states NEITHER the array nor the singular leaves the level unset.
    // System, not Sepia, is the exemplar here — Sepia now states a bare heading_color
    // of its own (a true-black heading ink over its near-black body text).
    assert!(themes
        .resolve(SYSTEM_ID)
        .heading_colors
        .iter()
        .all(Option::is_none));

    // A user override of a theme that states no per-level value of its own.
    let mut user = Themes::builtin();
    user.merge_over(
        Themes::parse_compiled(&format!(
            "[themes.{SYSTEM_ID}]\nheading_color_h2 = \"#123456\"\n\
                 heading_font_h2 = \"Georgia, serif\"\n"
        ))
        .unwrap(),
    );
    let sys = user.resolve(SYSTEM_ID);
    assert_eq!(
        crate::palette::to_hex_opaque(sys.heading_colors[1].expect("h2 override merged")),
        "#123456"
    );
    assert_eq!(
        sys.heading_fonts[1].as_ref().map(|f| f.as_str()),
        Some("\"Georgia\", serif")
    );
    // A level the user narrowed nothing for stays unset (system states no bare
    // heading colour either).
    assert!(sys.heading_colors[0].is_none());
    assert!(sys.heading_colors[4].is_none());
}

/// A level a theme fills with nonsense must FALL BACK, never reject the theme —
/// the same clamp-don't-reject discipline every geometry key follows (TDD 18.11).
#[test]
fn an_unparseable_heading_level_falls_back_to_the_bare_key() {
    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled(
            "[themes.novel]\nheading_color = \"#336699\"\nheading_font = \"Georgia, serif\"\n\
                 heading_color_h1 = \"not a colour\"\n\
                 heading_font_h1 = \"}} * {{ color: red; }}\"\n",
        )
        .unwrap(),
    );
    // A theme the built-ins do not state: nothing for the merge to preserve, so this
    // is the walk's own fall-back (a rejected key over a stated one is the merge's —
    // `a_rejected_user_colour_keeps_the_built_in_themes_own`).
    let sw = themes.resolve("novel");
    assert_eq!(
        crate::palette::to_hex_opaque(sw.heading_colors[0].expect("fell back")),
        crate::palette::to_hex_opaque(sw.heading_color.unwrap())
    );
    assert_eq!(
        sw.heading_fonts[0].as_ref().map(|f| f.as_str()),
        sw.heading_font.as_ref().map(|f| f.as_str())
    );
}

/// TDD 18.22 / 18.2 — the heading rule is INERT until a theme asks for it, and the
/// space above it is zero, so System registers exactly the heading tag it always did.
#[test]
fn the_heading_rule_and_space_above_are_absent_under_system() {
    let sys = Themes::builtin().resolve(SYSTEM_ID);
    for level in 0..HEADING_LEVELS {
        assert!(sys.heading_rule.is_absent_at(level));
    }
    assert!(sys.heading_rule.underline_color.iter().all(Option::is_none));
    assert_eq!(sys.metrics.heading_space_above, [0; HEADING_LEVELS]);
}

/// TDD 18.22 — both sides resolve independently, each with its own colour, and both
/// merge from a user file. Four keys, each of which must reach the resolved `Theme`;
/// the per-key merge list this once guarded no longer exists.
#[test]
fn a_theme_states_each_heading_rule_side_independently_and_merges() {
    // Synthetic rather than a built-in theme's own content on purpose — content is
    // free to change, this contract is not.
    let mut synth = Themes::builtin();
    synth.merge_over(
        Themes::parse_compiled(
            "[themes.sepia]\nheading_underline = \"single\"\n\
                 heading_underline_color = \"#3e6fa0\"\n\
                 heading_space_above_h1 = 16\nheading_space_above_h2 = 12\n\
                 heading_space_above_h3 = 8\nheading_space_above_h4 = 6\n\
                 heading_space_above_h5 = 6\n",
        )
        .unwrap(),
    );
    let t = synth.resolve("sepia");
    // The bare key reaches every level (TDD 18.32), so all five carry the rule.
    assert_eq!(
        t.heading_rule.underline,
        [LineStyle::Single; HEADING_LEVELS]
    );
    assert_eq!(
        crate::palette::to_hex_opaque(t.heading_rule.underline_color[0].expect("stated")),
        "#3e6fa0"
    );
    // This theme states no overline, so that side stays off.
    assert_eq!(t.heading_rule.overline, [LineStyle::None; HEADING_LEVELS]);
    assert_eq!(t.metrics.heading_space_above, [16, 12, 8, 6, 6]);

    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled(
            "[themes.sepia]\nheading_overline = \"double\"\n\
                 heading_underline = \"wavy\"\n\
                 heading_underline_color = \"#222222\"\nheading_space_above_h1 = 7\n",
        )
        .unwrap(),
    );
    let sep = themes.resolve("sepia");
    // The overline CLAMPS: Pango's attribute has only none/single, so a theme asking
    // for a double rule above gets a single one rather than a rejected theme.
    assert_eq!(
        sep.heading_rule.overline,
        [LineStyle::Double; HEADING_LEVELS]
    );
    assert_eq!(
        sep.heading_rule.overline[0].overline(),
        gtk::pango::Overline::Single
    );
    assert_eq!(
        sep.heading_rule.underline,
        [LineStyle::Wavy; HEADING_LEVELS]
    );
    assert_eq!(
        sep.heading_rule.underline[0].underline(),
        gtk::pango::Underline::Error
    );
    assert_eq!(
        crate::palette::to_hex_opaque(sep.heading_rule.underline_color[0].expect("merged")),
        "#222222"
    );
    // A level the theme narrows nothing for keeps the key's own floor (TDD 18.32),
    // which is what a short array used to buy by extending from it.
    assert_eq!(sep.metrics.heading_space_above, [7, 0, 0, 0, 0]);
}

/// TDD 18.11 — an unknown line style falls back to the key's floor. A theme file is
/// data from disk: a typo must cost the decoration, never the theme.
#[test]
fn an_unknown_line_style_falls_back_to_the_floor() {
    assert_eq!(LineStyle::parse("wavy"), Some(LineStyle::Wavy));
    assert_eq!(LineStyle::parse("  SINGLE "), Some(LineStyle::Single));
    assert_eq!(LineStyle::parse("squiggle"), None);
    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled("[themes.sepia]\nheading_underline = \"zigzag\"\n").unwrap(),
    );
    assert_eq!(
        themes.resolve("sepia").heading_rule.underline,
        [keys::HEADING_UNDERLINE.bound.line_floor(); HEADING_LEVELS]
    );
}

/// TDD 18.25 / 18.2 — the heading band is absent on every level under System, and a
/// theme that describes a band's *shape* without stating either a fill or a sprite has
/// described a decoration it never asked for.
#[test]
fn the_heading_band_is_absent_until_a_theme_states_a_fill_or_a_sprite() {
    let sys = Themes::builtin().resolve(SYSTEM_ID);
    assert!(sys.bands_nothing());
    // Against the SHIPPED value, not against the key's own floor. Comparing a
    // floored resolution to that same floor is a tautology that holds whatever the
    // shipped value says — which is what this assertion used to be, for the one
    // floor `[themes.system]` did not state at all.
    assert_eq!(sys.metrics.heading_band_radius, [0; HEADING_LEVELS]);
    assert!(sys.sprites.heading_band.iter().all(Option::is_none));

    let mut shape_only = Themes::builtin();
    shape_only.merge_over(
        Themes::parse_compiled(
            "[themes.sepia]\nheading_band_radius = 12\n\
                 heading_band_gradient_to_color = \"#ffffff\"\n",
        )
        .unwrap(),
    );
    assert!(shape_only.resolve("sepia").bands_nothing());
}

/// **A SPRITE alone is a band, on every surface** (SCHEMA § Headings —
/// `heading_band_sprite` "Outranks the fill and the gradient", with no fill
/// precondition, unlike the gradient row beside it).
///
/// This is the case a schema reader will write, and it used to produce **no band, no
/// sprite, no heading inset and no log line**: all three renderers required a stated
/// `heading_band_color` as well, agreed with each other, and disagreed with the
/// document. ScrAP-324's class with a third case added — "the reference resolved fine
/// and was then discarded for want of an unrelated key" is pixel-identical to "the
/// theme stated no sprite".
#[test]
fn a_band_sprite_needs_no_fill_beside_it() {
    let mut themes = Themes::builtin();
    themes.merge_over(Themes::parse_compiled("[themes.sepia]\nname = \"Sepia\"\n").unwrap());
    let mut t = themes.resolve("sepia");
    assert!(t.bands_nothing(), "the fixture starts unbanded");
    // Set the resolved reference directly: `resolve` never touches the filesystem, and
    // this is about the PRECEDENCE rather than about sprite validation.
    t.sprites.heading_band[0] = Some(crate::sprite::SpriteRef::File(std::path::PathBuf::from(
        "/x/band.png",
    )));
    assert!(
        !t.bands_nothing(),
        "a sprite alone makes the document banded"
    );
    let decor = t.heading_band_decor(0);
    assert!(decor.is_present(), "h1 carries a band");
    assert!(decor.sprite.is_some());
    // …and nothing else does, because the key was narrowed to h1.
    assert!(!t.heading_band_decor(1).is_present());
    // With no fill stated there is nothing to fall back to, which is what makes an
    // undecodable sprite here an EMPTY band rather than a wrongly-coloured one.
    assert_eq!(decor.without_sprite(), None);

    // A fill beside it survives as the fallback, and the sprite still outranks it.
    t.heading_band.fills[0] = crate::theme::parse_color("#123456");
    let decor = t.heading_band_decor(0);
    assert!(decor.sprite.is_some());
    assert_eq!(
        decor.without_sprite(),
        Some(crate::theme::BandPaint::Flat(
            crate::theme::parse_color("#123456").unwrap()
        ))
    );
}

/// **A BARE gradient is a broadcast, and a broadcast that does not reach every level is
/// not an authoring mistake.** The sibling test above covers the mistake: a gradient
/// STATED at a level that bands nothing. This covers the shape both `synthwave` and
/// `candy` actually ship — one bare `heading_band_gradient_to_color` above per-level
/// fills for the top levels only — which must resolve in SILENCE.
///
/// It is a test about the signal channel rather than about headings. Several manual
/// checks verify a theme by running it with warnings on and expecting silence, so three
/// warnings per theme on shipped defaults do not merely annoy: they spend the signal
/// those checks read, and every line a reader learns to skip past is one they will skip
/// past when it matters.
#[test]
fn a_bare_gradient_is_silent_at_the_levels_it_cannot_reach() {
    let cap = support::testlog::capture();
    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled(
            "[themes.broadcast]\nheading_band_color_h1 = \"#101010\"\n\
             heading_band_gradient_to_color = \"#ffffff\"\n",
        )
        .unwrap(),
    );
    let t = themes.resolve("broadcast");
    assert!(
        !t.bands_nothing(),
        "h1 states a fill, so the theme does band something"
    );
    let noise: Vec<String> = cap
        .records()
        .into_iter()
        .filter(|r| r.message.contains("heading_band_gradient_to_color"))
        .map(|r| r.message)
        .collect();
    assert!(
        noise.is_empty(),
        "a bare gradient reaching levels that state no fill is the ordinary authoring \
         shape, not a mistake to report once per level: {noise:?}"
    );
}

/// **F-AP-B-304: a broadcast that lands NOWHERE is an authoring error, and was silent.**
///
/// The guard above is about the ordinary shape — one bare gradient, a fill on some
/// levels — and it must stay silent there. This is the other end: a bare gradient on a
/// theme that bands no heading at all is discarded five times over, and the per-level
/// loop cannot see it, because a theme stating the bare key states none of the levelled
/// spellings the loop asks about. A broadcast is only legitimate if it lands somewhere.
///
/// Warned ONCE, because there is one mistake — the same reasoning that made the
/// per-level version noise.
#[test]
fn a_bare_gradient_that_reaches_no_level_at_all_is_diagnosed_once() {
    let cap = support::testlog::capture();
    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled("[themes.nowhere]\nheading_band_gradient_to_color = \"#ffffff\"\n")
            .unwrap(),
    );
    let t = themes.resolve("nowhere");
    assert!(
        t.bands_nothing(),
        "precondition: this theme bands no heading at all, which is what makes the \
         broadcast reach nothing"
    );
    let noise: Vec<String> = cap
        .records()
        .into_iter()
        .filter(|r| r.message.contains("heading_band_gradient_to_color"))
        .map(|r| r.message)
        .collect();
    assert_eq!(
        noise.len(),
        1,
        "exactly one line: one mistake, not one per level — {noise:?}"
    );
    assert!(
        noise[0].contains("at every level"),
        "and it says the key reached nothing rather than naming one level: {noise:?}"
    );
}

/// A gradient's second stop with no first one renders nothing — SCHEMA says so, and it
/// is now SAID rather than done in silence.
#[test]
fn a_gradient_with_no_fill_beneath_it_is_ignored_and_diagnosed() {
    let cap = support::testlog::capture();
    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled(
            "[themes.gradonly]\nheading_band_gradient_to_color_h1 = \"#ffffff\"\n",
        )
        .unwrap(),
    );
    let t = themes.resolve("gradonly");
    assert!(
        t.bands_nothing(),
        "a gradient cannot conjure the band it is a second stop of"
    );
    assert!(
        cap.logged(
            log::Level::Warn,
            "heading_band_gradient_to_color_h1 is ignored"
        ),
        "a discarded key that renders nothing must say so: {:?}",
        cap.records()
    );
}

/// TDD 18.25 — per-level fills, a gradient stop and a radius all resolve and merge,
/// and an unstated level carries no band.
#[test]
fn a_theme_bands_the_levels_it_names_and_no_others() {
    // Synthetic rather than a built-in theme's own content on purpose — content is
    // free to change, this contract is not.
    let mut synth = Themes::builtin();
    synth.merge_over(
        Themes::parse_compiled(
            "[themes.sepia]\nheading_band_color_h1 = \"#6c2a92\"\n\
                 heading_band_color_h2 = \"#9e1449\"\n\
                 heading_band_gradient_to_color = \"#101a4d\"\nheading_band_radius = 8\n",
        )
        .unwrap(),
    );
    let t = synth.resolve("sepia");
    assert!(!t.bands_nothing());
    assert_eq!(
        crate::palette::to_hex_opaque(t.heading_band.fills[0].expect("h1 is banded")),
        "#6c2a92"
    );
    assert_eq!(
        crate::palette::to_hex_opaque(t.heading_band.fills[1].expect("h2 is banded")),
        "#9e1449"
    );
    // h3..h5 are left empty on purpose — banding every level is a stack of stripes.
    assert!(t.heading_band.fills[2].is_none());
    assert!(t.heading_band.fills[4].is_none());
    // The gradient stop is stated bare, so it reaches every level.
    assert!(t.heading_band.gradient_to.iter().all(Option::is_some));
    assert_eq!(t.metrics.heading_band_radius, [8; HEADING_LEVELS]);

    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled(
            "[themes.sepia]\nheading_band_color_h2 = \"#abcdef\"\n\
                 heading_band_radius = 999\n",
        )
        .unwrap(),
    );
    let sep = themes.resolve("sepia");
    assert!(sep.heading_band.fills[0].is_none());
    assert_eq!(
        crate::palette::to_hex_opaque(sep.heading_band.fills[1].expect("merged")),
        "#abcdef"
    );
    // A hostile radius is CLAMPED into the metric range, never rejected (TDD 18.11).
    assert_eq!(
        sep.metrics.heading_band_radius,
        [keys::HEADING_BAND_RADIUS.bound.int_range().max; HEADING_LEVELS]
    );
}

/// TDD 18.54 — a scene's ANCHOR is per level, `Option`-shaped, and falls back to the
/// bare key exactly as every other heading-levelled key does.
///
/// Three claims, because they are one contract: a narrowed spelling reaches its own
/// level, the bare spelling reaches every level the theme did not narrow, and a level
/// with no answer anywhere stays `None` — which is not "no scene" but "a scene fitted to
/// the band's right edge", the rendering the key was added beside (`SceneAnchor`).
#[test]
fn a_scene_anchor_is_per_level_and_absent_means_fitted() {
    let sys = Themes::builtin().resolve(SYSTEM_ID);
    assert!(
        sys.heading_band.scene_anchor.iter().all(Option::is_none),
        "System pins no scene anywhere, so it renders as it did before the key existed"
    );

    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled(
            "[themes.synthwave]\nheading_band_scene_anchor = \"bottom-left\"\n\
                 heading_band_scene_anchor_h1 = \"top-right\"\n",
        )
        .unwrap(),
    );
    let sw = themes.resolve("synthwave");
    assert_eq!(sw.heading_band.scene_anchor[0], Some(SceneAnchor::TopRight));
    for level in 1..HEADING_LEVELS {
        assert_eq!(
            sw.heading_band.scene_anchor[level],
            Some(SceneAnchor::BottomLeft),
            "level {level} takes the bare key"
        );
    }
}

/// A corner this build does not know leaves the scene FITTED rather than failing the
/// theme (TDD 18.11) — and the distinction matters here in a way it does not for a
/// colour: the fallback is a different RENDERING, not a different value, so a typo
/// costs the theme its corner and nothing else.
#[test]
fn an_unknown_scene_anchor_falls_back_to_the_fitted_scene() {
    let mut themes = Themes::builtin();
    themes.merge_over(
        Themes::parse_compiled("[themes.synthwave]\nheading_band_scene_anchor_h1 = \"middle\"\n")
            .unwrap(),
    );
    assert!(themes.resolve("synthwave").heading_band.scene_anchor[0].is_none());
}

/// The shipped Candy theme pins its two banded levels, and they differ — h1 bursts from
/// the top-right, h2 scatters along the bottom-right. Asserted because the two anchors
/// being DIFFERENT is the design (one hand at two volumes, `data/themes.toml`), and a
/// copy-paste that made them equal would look perfectly reasonable in the file.
#[test]
fn candy_pins_its_two_banded_levels_to_different_corners() {
    let candy = Themes::builtin().resolve("candy");
    assert_eq!(
        candy.heading_band.scene_anchor[0],
        Some(SceneAnchor::TopRight)
    );
    assert_eq!(
        candy.heading_band.scene_anchor[1],
        Some(SceneAnchor::BottomRight)
    );
    assert!(candy.sprites.heading_band_scene[0].is_some());
    assert!(candy.sprites.heading_band_scene[1].is_some());
    for level in 2..HEADING_LEVELS {
        assert!(
            candy.sprites.heading_band_scene[level].is_none(),
            "only the two banded levels carry sparkles"
        );
    }
}
