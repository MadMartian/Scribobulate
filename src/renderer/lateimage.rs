//! One image of the document, shown now or once it has been fetched (TDD 14.13).
//!
//! A remote image that is not in the cache leaves a placeholder in the page, in the widget
//! the image will be shown in. When it arrives it takes the placeholder's place there, so
//! the text, every offset into it and the selection stay as they are, and nothing is
//! rendered again. The render the placeholder belongs to is the only one it can reach: a
//! zoom, an edit, a theme change or a reload makes other widgets, which wait for
//! themselves, and what waits holds only weak references.

use super::image::{declared_extent, fit_within, image_placeholder_tooltip, Extent};
use super::picture::DeclaredSize;
use crate::codeview::CodePreviewView;
use crate::icons::Icon;
use crate::imagecache::{address_to_fetch, load_texture, when_fetched, LoadedImage};
use crate::links::{resolve_image, ImageResolution};
use gtk::glib;
use gtk::prelude::*;
use std::path::PathBuf;

/// What stands for an image that is being fetched, and for one that cannot be shown.
pub(super) const AWAITED: Icon = Icon::UnsafeImages;
pub(super) const BROKEN: Icon = Icon::ImageMissing;

/// An image of the document, with everything it takes to show it after the render that
/// met it is over.
pub(super) struct ImageSlot {
    /// What to show, best first: one address for a Markdown image, and each of a
    /// `<picture>`'s. Never empty.
    pub(super) candidates: Vec<String>,
    pub(super) doc_dir: Option<PathBuf>,
    pub(super) allow_unsafe_images: bool,
    pub(super) zoom: f64,
    pub(super) declared: Option<DeclaredSize>,
    /// The tab to tell of an image refused for its content (TDD 2.23c), `None` for a
    /// render no reader sees.
    pub(super) notice_tab: Option<crate::winstate::TabId>,
}

/// What stands in the page for an [`ImageSlot`].
pub(super) enum Shown {
    Image(LoadedImage),
    /// Nothing yet: `uri` is to be fetched, for the slot's candidate `candidate`.
    Awaited {
        candidate: usize,
        uri: String,
    },
    /// No candidate can be shown. The last one, being the `<img>` of a `<picture>`, says why.
    Broken(ImageResolution),
}

impl ImageSlot {
    fn resolve(&self, src: &str) -> ImageResolution {
        resolve_image(src, self.doc_dir.as_deref(), self.allow_unsafe_images)
    }

    /// What to show, going by the candidates from `first` on. The first that can be shown
    /// wins, so one still to be fetched is waited for before the next is tried.
    pub(super) fn show_from(&self, first: usize) -> Shown {
        for (candidate, src) in self.candidates.iter().enumerate().skip(first) {
            let resolution = self.resolve(src);
            if let Some(image) = load_texture(&resolution, self.zoom) {
                return Shown::Image(image);
            }
            if let Some(uri) = address_to_fetch(&resolution) {
                let uri = uri.to_owned();
                return Shown::Awaited { candidate, uri };
            }
        }
        Shown::Broken(self.resolve(self.last()))
    }

    fn last(&self) -> &str {
        self.candidates.last().map_or("", String::as_str)
    }

    /// What the placeholder is called while candidate `candidate` is fetched.
    pub(super) fn awaited_name(&self, candidate: usize) -> String {
        let src = self.candidates.get(candidate).map_or("", String::as_str);
        format!("Loading image: {src}")
    }

    /// What the placeholder is called when the slot is [`Shown::Broken`]: the reason.
    pub(super) fn broken_name(&self, resolution: &ImageResolution) -> String {
        image_placeholder_tooltip(resolution, false, self.last()).unwrap_or_default()
    }

    /// If the placeholder stands in for an image the XInclude screen refused, tell the
    /// screen which document is showing it, so the notice reaches that document's window
    /// (TDD 2.23c; Status-notice CAM row 9).
    pub(super) fn report_refused(&self, resolution: &ImageResolution) {
        let Some(tab) = self.notice_tab else { return };
        if let Some(origin) = super::image::xinclude_refused_origin(resolution) {
            crate::imagedecode::report_shown_refusal(
                crate::imagedecode::RefusalTarget::Document(tab),
                &origin,
            );
        }
    }
}

/// The picture for `image`, and the size it is to be shown at in a pane wide enough: the
/// caller registers that with the view.
pub(super) fn picture(
    image: &LoadedImage,
    declared: Option<DeclaredSize>,
    zoom: f64,
) -> (gtk::Picture, Extent) {
    // GTK4Rs/AP-58 (researcher-sourced, 4.6 source-verified): an anchored GtkPicture
    // defaults to `can_shrink` → `min_width` 0, so the GtkTextView measures its
    // HEIGHT at for-width 0, which gtk_picture_measure short-circuits to height 0 →
    // the picture blanks (the rest of the doc renders). A definite size_request
    // (w AND h) lifts the minimum off 0 so it paints.
    //
    // Display policy (`max-width: 100%`): the image is shown at min(zoomed, pane)
    // — scaled down to fit a narrow pane, never upscaled past the size zoom asks
    // for. The ZOOMED size is registered in the view's `image_bounded`;
    // `CodePreviewView::size_allocate` clamps it to the live column each width
    // change (aspect preserved), so a too-wide image fits instead of forcing an
    // over-wide line → GTK4Rs/AP-22/23 blank. The initial `set_size_request` is only a
    // first-frame SEED: it must be nonzero (GTK4Rs/AP-58) but not absurdly over-wide, or
    // the pre-allocate frame flashes the GTK4Rs/AP-22/23 transient; size_allocate then
    // scales it up (to the pane) or down (to fit) as needed.
    //
    // The zoom term is applied HERE, once, rather than in the allocation path: a
    // zoom step re-renders the whole preview (`window/zoom.rs`), so a render-time
    // value is always current, and `size_allocate` is the last place this project
    // wants a second consumer of anything (GTK4Rs/AP-22/GTK4Rs/AP-29). TDD 13.11.
    let extent = declared_extent(image.intrinsic.w, image.intrinsic.h, declared, zoom);
    const INIT_SEED_W: i32 = 640;
    let seed = fit_within(extent, extent.w.min(INIT_SEED_W));
    let pic = gtk::Picture::for_paintable(&image.texture);
    pic.set_halign(gtk::Align::Start);
    pic.set_size_request(seed.w, seed.h);
    pic.set_can_shrink(true);
    // An animated richimg-owned format gets an `AnimatedPaintable` instead of
    // the plain still texture above — everything else about this anchor
    // (sizing, the selection-tint overlay, the buffer insert) is UNCHANGED for both
    // cases. The encoded bytes are deduped against any other picture currently showing
    // the same file (`animation::source::shared`) before the paintable opens its own
    // decoder — decoder state itself is never shared (TDD "Animation state").
    if let Some(bytes) = image.animation.clone() {
        if let Some(animated) =
            crate::animation::paintable::AnimatedPaintable::new(pic.upcast_ref(), bytes)
        {
            pic.set_paintable(Some(&animated));
        }
    }
    (pic, extent)
}

/// `child` under a selection tint, and the tint. The GtkTextView highlights surrounding
/// text but never an anchored widget, so a click-through box is drawn over it when it falls
/// inside the buffer selection (toggled by the preview's `connect_selection_marks`).
pub(super) fn under_tint(child: &impl IsA<gtk::Widget>) -> (gtk::Overlay, gtk::Widget) {
    let tint = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tint.add_css_class("scrib-image-sel");
    tint.set_can_target(false);
    tint.set_visible(false);
    let overlay = gtk::Overlay::new();
    overlay.set_halign(gtk::Align::Start);
    overlay.set_child(Some(child));
    overlay.add_overlay(&tint);
    (overlay, tint.upcast())
}

/// The placeholder for an image that is not here: `icon` and `name` say why, or that it is
/// still coming.
pub(super) fn placeholder(icon: Icon, name: &str, zoom: f64) -> gtk::Image {
    // GtkImage with "image-missing" is a GTK built-in fallback icon available on
    // every GTK4 installation; set_pixel_size sets both its natural width and
    // height (no GTK4Rs/AP-58 issue — GtkImage reports a definite size, unlike GtkPicture
    // with can_shrink).
    let icon = gtk::Image::from_icon_name(icon.name());
    // A design-time metric at zoom 1.0, scaled explicitly like every other pixel
    // metric — otherwise a document of blocked images is the one document whose
    // zoom control does nothing at all (TDD 13.11).
    const BROKEN_IMAGE_PX: i32 = 32;
    icon.set_pixel_size(crate::theme::px(BROKEN_IMAGE_PX, zoom).max(1));
    icon.set_halign(gtk::Align::Start);
    // TDD 18.20: reachable by the generated theme sheet (`preview/css.rs`), where
    // it was previously invisible to mechanism C — no class meant no theme could
    // reach it, so it sat on desktop colours under every reading theme.
    icon.add_css_class("scrib-broken-image");
    crate::a11y::name(&icon, name);
    icon
}

/// Where in the page an awaited image goes. Weak, so a page rendered again or closed takes
/// its placeholders with it whatever is still being fetched.
#[derive(Clone)]
struct Place {
    overlay: glib::WeakRef<gtk::Overlay>,
    anchor: glib::WeakRef<gtk::TextChildAnchor>,
}

/// Have the image from `uri`, for `slot`'s candidate `candidate`, take the place of the
/// placeholder in `overlay` once it has been fetched.
pub(super) fn await_image(
    slot: ImageSlot,
    candidate: usize,
    uri: &str,
    overlay: &gtk::Overlay,
    anchor: &gtk::TextChildAnchor,
) {
    let place = Place {
        overlay: overlay.downgrade(),
        anchor: anchor.downgrade(),
    };
    let on_page = place.overlay.clone();
    when_fetched(
        uri,
        move || on_page.upgrade().is_some(),
        move |image| {
            let shown = match image {
                Some(image) => Shown::Image(image),
                None => slot.show_from(candidate + 1),
            };
            settle(slot, shown, &place);
        },
    );
}

fn settle(slot: ImageSlot, shown: Shown, place: &Place) {
    let (Some(overlay), Some(anchor)) = (place.overlay.upgrade(), place.anchor.upgrade()) else {
        return;
    };
    let say = |icon: Icon, name: &str| {
        if let Some(placeholder) = overlay.child().and_downcast::<gtk::Image>() {
            placeholder.set_icon_name(Some(icon.name()));
            crate::a11y::name(&placeholder, name);
        }
    };
    match shown {
        Shown::Image(image) => put_in(slot, image, &overlay, &anchor),
        Shown::Awaited { candidate, uri } => {
            say(AWAITED, &slot.awaited_name(candidate));
            await_image(slot, candidate, &uri, &overlay, &anchor);
        }
        Shown::Broken(resolution) => {
            say(BROKEN, &slot.broken_name(&resolution));
            slot.report_refused(&resolution);
        }
    }
}

/// Show `image` in `overlay` instead of the placeholder. The view says when, since the
/// page grows by it.
fn put_in(
    slot: ImageSlot,
    image: LoadedImage,
    overlay: &gtk::Overlay,
    anchor: &gtk::TextChildAnchor,
) {
    let view = overlay
        .ancestor(CodePreviewView::static_type())
        .and_downcast::<CodePreviewView>();
    let Some(view) = view else {
        // Rendered, and not shown in any view.
        return;
    };
    let overlay = overlay.downgrade();
    view.grow_at(anchor, move |view| {
        if let Some(overlay) = overlay.upgrade() {
            let (pic, extent) = picture(&image, slot.declared, slot.zoom);
            overlay.set_child(Some(&pic));
            view.add_image_bounded(pic.upcast(), extent);
        }
    });
}
