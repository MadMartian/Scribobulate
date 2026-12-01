//! The theme-sprite painting seam's pixel cache: a texture's pixels as a cairo image
//! surface, converted ONCE.
//!
//! # Why this exists
//!
//! The app forces `GSK_RENDERER=cairo` on every platform. GTK 4.6.9's Cairo texture
//! node (`gsk_texture_node_draw`, `gskrendernodeimpl.c`) calls `gdk_texture_download_surface`
//! on EVERY draw: a new ARGB32 image surface, and a byte loop that converts the
//! texture's straight RGBA into premultiplied BGRA. There is no cache on that path (the
//! node's `render_data` slot is the GL renderer's), no `GdkMemoryFormat` avoids the
//! conversion through `append_texture`, and a `push_repeat` re-renders its child into a
//! fresh similar surface on top of it. A themed document therefore paid one conversion
//! per sprite per frame, per keystroke. The same shape holds in 4.22.4 and 4.24.1.
//!
//! The way out is to paint through a cairo node (`Snapshot::append_cairo`), which records
//! a cairo drawing and replays it without ever asking GDK to download a texture, and to
//! hand that drawing a surface converted once: [`cached_surface`]. The replay is not free
//! (about two composites of what the node covers), so a tile takes this route only where
//! it measured cheaper than the repeat node; `widgets::spriteroute` decides.
//!
//! # The cache
//!
//! A main-thread map keyed by the texture's object pointer, holding a `glib::WeakRef` to
//! the texture beside the surface.
//!
//! - **The pointer is only a key; the weak ref is the identity.** A freed texture's
//!   address can be handed to a different texture, so a hit counts only while the
//!   entry's weak ref still upgrades. GLib clears every weak ref to an object before its
//!   memory is freed, so an entry whose weak ref upgrades was made from the very texture
//!   now at that address: a reused address always finds a dead entry, which is dropped
//!   and replaced. [`lookup`] is that rule, unit-tested over plain `Rc` weak refs.
//! - **Nothing outlives its theme or its texture.** A theme change empties the cache
//!   outright ([`clear`], from `sprite::clear_cache`), whether or not anything is painted
//!   afterwards — a switch to a theme with no sprites paints nothing that would otherwise
//!   reach a miss, and TDD 18.58 says switching away is what frees the old rasters. Short
//!   of that, every miss first drops the entries whose texture is gone, so a dropped
//!   widget or an animated sprite's retired frame releases its surface at the next miss.
//!   The cache holds the texture only weakly, so it never keeps one alive that the owners
//!   have released.
//! - **Bounded by bytes, not entries.** [`MAX_CACHED_BYTES`] caps the pixel memory the
//!   surfaces hold in total; past it the least recently used are evicted. This is safe
//!   because an entry is a pure derivation of its texture: evicting one costs a single
//!   re-conversion on the next paint. A cyclic paint order larger than the budget evicts
//!   every entry before its next use, and then each paint converts AND replays, a little
//!   dearer than the GSK route it replaced, never a wrong picture.
//! - **A surface over a quarter of the budget is not cached at all**
//!   ([`MAX_CACHED_SURFACE_BYTES`]): [`cached_surface`] declines
//!   it without converting, and the caller paints it through GSK's texture or repeat
//!   node, which converts it inside GTK on every draw, exactly as before this cache
//!   existed. That is the residual cost, and it is the price of one large sprite never
//!   evicting the small tiles that make up the hit rate (a theme sprite may be up to
//!   as large as `sprite::MAX_SPRITE_PIXELS` allows).
//! - **A sprite is held twice while it paints.** `sprite`'s own caches keep the decoded
//!   texture, and this keeps a premultiplied copy of each one painted through a cairo
//!   node — up to [`MAX_CACHED_BYTES`] of copies. The budget is deliberately small next
//!   to the document: it covers a theme's sprites, and **document images and
//!   `animation::paintable` never come through here**, so the memory-growth and RSS gates
//!   (POLICY § Per-render memory-growth class, TDD 6.6-6.8) see no second copy of a large
//!   picture.
//!
//! The eviction arithmetic is [`ByteBudget`], generic and GTK-free, so it is unit-tested
//! without a display.

use std::cell::RefCell;
use std::collections::HashMap;

use gtk::gdk::prelude::{TextureExt, TextureExtManual};
use gtk::glib::object::{ObjectExt, ObjectType};
use gtk::{cairo, gdk, glib};

/// Total pixel memory the cached surfaces may hold. See the module docs for why
/// exceeding it is a performance event and never a correctness one.
pub(crate) const MAX_CACHED_BYTES: usize = 32 * 1024 * 1024;

/// The largest single surface the cache keeps: a quarter of [`MAX_CACHED_BYTES`]. See the
/// module docs for what a larger sprite costs instead.
pub(crate) const MAX_CACHED_SURFACE_BYTES: usize = MAX_CACHED_BYTES / 4;

/// A byte-budgeted least-recently-used map. GTK-free so the policy is testable plainly.
pub(crate) struct ByteBudget<V> {
    slots: HashMap<usize, Slot<V>>,
    bytes: usize,
    budget: usize,
    clock: u64,
}

struct Slot<V> {
    value: V,
    bytes: usize,
    used: u64,
}

impl<V: Clone> ByteBudget<V> {
    pub(crate) fn new(budget: usize) -> Self {
        Self {
            slots: HashMap::new(),
            bytes: 0,
            budget,
            clock: 0,
        }
    }

    /// The value for `key`, marking it most recently used.
    pub(crate) fn get(&mut self, key: usize) -> Option<V> {
        self.clock += 1;
        let clock = self.clock;
        let slot = self.slots.get_mut(&key)?;
        slot.used = clock;
        Some(slot.value.clone())
    }

    pub(crate) fn remove(&mut self, key: usize) {
        if let Some(slot) = self.slots.remove(&key) {
            self.bytes -= slot.bytes;
        }
    }

    /// Keep only the entries `keep` accepts.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&V) -> bool) {
        let mut freed = 0;
        self.slots.retain(|_, slot| {
            let keeps = keep(&slot.value);
            if !keeps {
                freed += slot.bytes;
            }
            keeps
        });
        self.bytes -= freed;
    }

    /// Store `value` (`bytes` large) under `key`, evicting the least recently used until
    /// it fits. Returns `false`, storing nothing, when `bytes` alone exceeds the budget.
    pub(crate) fn insert(&mut self, key: usize, value: V, bytes: usize) -> bool {
        self.remove(key);
        if bytes > self.budget {
            return false;
        }
        while self.bytes + bytes > self.budget {
            let Some(oldest) = self
                .slots
                .iter()
                .min_by_key(|(_, slot)| slot.used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            self.remove(oldest);
        }
        self.clock += 1;
        self.slots.insert(
            key,
            Slot {
                value,
                bytes,
                used: self.clock,
            },
        );
        self.bytes += bytes;
        true
    }

    /// Drop every entry.
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.bytes = 0;
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

/// The entry for `key` if `alive` accepts it. Otherwise `None`, after dropping that entry
/// and every other one `alive` rejects — the miss path's prune.
///
/// `alive` is the identity test: in [`cached_surface`] it is "the weak ref still
/// upgrades", which is what makes a key that is only an address safe (module docs).
fn lookup<V: Clone>(
    cache: &mut ByteBudget<V>,
    key: usize,
    alive: impl Fn(&V) -> bool,
) -> Option<V> {
    if let Some(hit) = cache.get(key) {
        if alive(&hit) {
            return Some(hit);
        }
    }
    // A dead entry under `key` goes with the rest.
    cache.retain(alive);
    None
}

#[derive(Clone)]
struct Cached {
    texture: glib::WeakRef<gdk::Texture>,
    surface: cairo::ImageSurface,
}

thread_local! {
    static CACHE: RefCell<ByteBudget<Cached>> = RefCell::new(ByteBudget::new(MAX_CACHED_BYTES));
    /// How many textures have been converted, for the test proving a repeat paint does
    /// not convert again.
    #[cfg(test)]
    static CONVERSIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `tex`'s pixels as a premultiplied ARGB32 cairo image surface, freshly converted.
///
/// `Texture::download` writes `GDK_MEMORY_DEFAULT`, which is premultiplied BGRA on a
/// little-endian host (premultiplied ARGB on a big-endian one): byte-for-byte cairo's
/// `ARgb32`. The surface's own stride is passed, since cairo rounds a row up; wrapping
/// the texture's straight RGBA bytes directly would be wrong on both counts.
fn convert(tex: &gdk::Texture) -> Option<cairo::ImageSurface> {
    let (w, h) = (tex.width(), tex.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let stride = usize::try_from(surface.stride()).ok()?;
    {
        let mut data = surface.data().ok()?;
        tex.download(&mut data, stride);
    }
    #[cfg(test)]
    CONVERSIONS.with(|c| c.set(c.get() + 1));
    Some(surface)
}

/// `tex`'s pixels as a cairo surface, converted once while the texture lives (see the
/// module docs). `None` when the texture is empty, when its surface would exceed
/// [`MAX_CACHED_SURFACE_BYTES`] (declined without converting), or when cairo cannot
/// allocate; the caller then paints through GSK.
pub(crate) fn cached_surface(tex: &gdk::Texture) -> Option<cairo::ImageSurface> {
    let key = tex.as_ptr() as usize;
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(hit) = lookup(&mut cache, key, |e: &Cached| e.texture.upgrade().is_some()) {
            return Some(hit.surface);
        }
        let bytes = surface_bytes(tex.width(), tex.height())?;
        if !admits(bytes) {
            return None;
        }
        let surface = convert(tex)?;
        cache.insert(
            key,
            Cached {
                texture: tex.downgrade(),
                surface: surface.clone(),
            },
            bytes,
        );
        Some(surface)
    })
}

/// The bytes a `w`×`h` ARGB32 cairo surface allocates (its stride times its height), or
/// `None` for a size cairo would refuse.
fn surface_bytes(w: i32, h: i32) -> Option<usize> {
    let row = cairo::Format::ARgb32
        .stride_for_width(u32::try_from(w).ok()?)
        .ok()?;
    usize::try_from(row)
        .ok()?
        .checked_mul(usize::try_from(h).ok()?)
}

/// Whether a surface of `bytes` may be kept: at most [`MAX_CACHED_SURFACE_BYTES`].
fn admits(bytes: usize) -> bool {
    bytes <= MAX_CACHED_SURFACE_BYTES
}

/// Empty the cache. Called by `sprite::clear_cache` on a theme change (module docs).
pub(crate) fn clear() {
    CACHE.with(|cache| cache.borrow_mut().clear());
}

/// Textures converted so far on this thread.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn conversions() -> u64 {
    CONVERSIONS.with(|c| c.get())
}

/// Entries held and the bytes they hold. A test seam, and it does NOT prune: production
/// prunes on a miss, and a seam that pruned too would hide a missing prune. Counted by
/// `sprite::occupancy` for TDD 18.58.
#[cfg(test)]
pub(crate) fn occupancy() -> (usize, usize) {
    CACHE.with(|cache| {
        let cache = cache.borrow();
        (cache.len(), cache.bytes())
    })
}

#[cfg(test)]
mod budget_tests {
    use super::ByteBudget;

    /// **The least recently USED entry goes first, and a read counts as a use.**
    ///
    /// Mutation check (killed): evicting by insertion order (ignoring `get`'s bump) makes
    /// `a` the victim and fails the final assertion; evicting the MOST recent makes `c`
    /// the victim and fails the first.
    #[test]
    fn eviction_takes_the_least_recently_used_entry() {
        let mut c = ByteBudget::new(100);
        assert!(c.insert(1, "a", 40));
        assert!(c.insert(2, "b", 40));
        assert_eq!(c.get(1), Some("a"), "a is read, so b is now the oldest");
        assert!(c.insert(3, "c", 40));
        assert_eq!(c.get(2), None, "b was the least recently used");
        assert_eq!(c.get(1), Some("a"));
        assert_eq!(c.get(3), Some("c"));
        assert_eq!(c.bytes(), 80);
    }

    /// **A value larger than the whole budget is refused, and displaces nothing.**
    ///
    /// Mutation check (killed): dropping the `bytes > budget` guard evicts everything and
    /// then stores the oversize value, failing both assertions.
    #[test]
    fn a_value_over_the_whole_budget_is_not_stored() {
        let mut c = ByteBudget::new(100);
        assert!(c.insert(1, "a", 60));
        assert!(!c.insert(2, "huge", 101));
        assert_eq!((c.len(), c.bytes()), (1, 60));
    }

    /// **Replacing a key, pruning and clearing all keep the byte count honest.**
    ///
    /// The replacement fits without any eviction (20 + 30 + 40 is under the budget), so
    /// nothing but the `remove` in `insert` can take the replaced 20 off the count.
    ///
    /// Mutation check (killed): deleting that `remove` counts 90 where 70 are held;
    /// not subtracting in `retain` leaves `bytes` above the sum of the survivors; not
    /// zeroing `bytes` in `clear` leaves it above 0 with no entries.
    #[test]
    fn replacing_pruning_and_clearing_keep_the_byte_count_exact() {
        let mut c = ByteBudget::new(100);
        assert!(c.insert(1, 1u8, 20));
        assert!(c.insert(2, 2u8, 30));
        assert!(c.insert(1, 3u8, 40), "replacing 1 frees its 20 first");
        assert_eq!((c.len(), c.bytes()), (2, 70));
        c.retain(|v| *v != 2);
        assert_eq!((c.len(), c.bytes()), (1, 40));
        c.clear();
        assert_eq!((c.len(), c.bytes()), (0, 0));
    }
}

#[cfg(test)]
mod admission_tests {
    use super::{admits, surface_bytes, MAX_CACHED_SURFACE_BYTES};

    /// **A surface exactly at the cap is kept; one byte over is not.** The size is cairo's
    /// own stride times the height.
    ///
    /// Mutation check (killed): `<` for `<=` in `admits` refuses the surface at the cap;
    /// `>=`-style off-by-one the other way admits the one over it.
    #[test]
    fn the_cap_is_inclusive_and_exact() {
        assert!(admits(MAX_CACHED_SURFACE_BYTES));
        assert!(!admits(MAX_CACHED_SURFACE_BYTES + 1));
        // A 1024-wide ARGB32 row is 4096 bytes, so this many rows land exactly on the cap.
        let rows = i32::try_from(MAX_CACHED_SURFACE_BYTES / 4096).unwrap();
        assert_eq!(surface_bytes(1024, rows), Some(MAX_CACHED_SURFACE_BYTES));
        assert!(admits(surface_bytes(1024, rows).unwrap()));
        assert!(!admits(surface_bytes(1024, rows + 1).unwrap()));
        // cairo rounds a row up to a multiple of 4 bytes: 1 px wide is still 4.
        assert_eq!(surface_bytes(1, 3), Some(12));
        assert_eq!(surface_bytes(-1, 3), None);
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::{lookup, ByteBudget};
    use std::rc::{Rc, Weak};

    /// **A dead entry under a reused key is never served, and the miss prunes.** The
    /// address-reuse case, with a plain `Rc` standing in for a texture: an entry made from
    /// one object whose key (an address) now names another. Its weak ref is dead, so the
    /// lookup misses, drops it, and drops every other dead entry with it; a live entry is
    /// served.
    ///
    /// Mutation check (killed): serving a hit without the liveness test returns the dead
    /// entry and fails the first assertion; skipping the `retain` leaves both dead
    /// entries counted.
    #[test]
    fn a_dead_entry_under_a_reused_key_is_never_served() {
        let alive = |w: &Weak<u8>| w.upgrade().is_some();
        let mut cache: ByteBudget<Weak<u8>> = ByteBudget::new(100);
        let gone = Rc::new(1u8);
        let other_gone = Rc::new(2u8);
        let live = Rc::new(3u8);
        assert!(cache.insert(7, Rc::downgrade(&gone), 10));
        assert!(cache.insert(8, Rc::downgrade(&other_gone), 10));
        assert!(cache.insert(9, Rc::downgrade(&live), 10));
        drop(gone);
        drop(other_gone);
        // Key 7 is now "a different texture at the same address".
        assert!(
            lookup(&mut cache, 7, alive).is_none(),
            "a dead weak ref under the key must be a miss"
        );
        assert_eq!(
            (cache.len(), cache.bytes()),
            (1, 10),
            "both dead entries pruned"
        );
        let hit = lookup(&mut cache, 9, alive).expect("a live entry is served");
        assert!(Weak::ptr_eq(&hit, &Rc::downgrade(&live)));
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_tests {
    use super::{cached_surface, conversions, occupancy};
    use gtk::gdk;
    use gtk::glib::object::{Cast, ObjectExt};

    /// A `w`×`h` texture of straight (non-premultiplied) RGBA bytes, no display or loader.
    fn texture(w: i32, h: i32, rgba: [u8; 4]) -> gdk::Texture {
        let bytes = gtk::glib::Bytes::from_owned(rgba.repeat((w * h) as usize));
        gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::R8g8b8a8, &bytes, w as usize * 4).upcast()
    }

    /// A live, cached texture, taken first by a test that counts entries: its miss prunes
    /// whatever earlier tests left dead, so the counts that follow start from live ones.
    fn settled() -> gdk::Texture {
        let warm = texture(1, 1, [9, 9, 9, 255]);
        cached_surface(&warm).expect("converts");
        warm
    }

    /// **A repeat request for the same live texture reuses ONE surface, pointer-equal, and
    /// converts once.** This is the property the whole change exists for: before it, every
    /// paint converted every sprite's pixels again inside GTK.
    ///
    /// Asserted on the surface's raw pointer and on the conversion counter, two witnesses
    /// that fail differently (a cache that returned an equal copy would keep the pointer
    /// test red and the counter at 2).
    ///
    /// Mutation check (killed): making `cached_surface` skip the lookup converts on every
    /// call, failing the counter and the pointer assertion.
    #[gtktest::test]
    fn drawing_the_same_texture_twice_reuses_one_surface() {
        let tex = texture(4, 4, [10, 20, 30, 255]);
        let before = conversions();
        let first = cached_surface(&tex).expect("converts");
        let second = cached_surface(&tex).expect("hits");
        assert_eq!(
            first.to_raw_none(),
            second.to_raw_none(),
            "the second request must be the cached surface itself"
        );
        assert_eq!(
            conversions() - before,
            1,
            "one conversion, not one per paint"
        );
    }

    /// **The surface carries the texture's pixels as premultiplied ARGB32.** A
    /// half-transparent pixel pins the premultiply.
    ///
    /// Mutation check (killed): downloading straight RGBA into the surface (the
    /// "wrap the bytes directly" shortcut) swaps red and blue and leaves the colour
    /// unpremultiplied, failing the channel assertions.
    #[gtktest::test]
    fn the_surface_holds_premultiplied_argb32() {
        use gtk::cairo;
        let tex = texture(2, 1, [200, 100, 50, 128]);
        let cached = cached_surface(&tex).expect("converts");
        // The cache keeps its own reference, so its surface cannot be borrowed for data:
        // composite it onto a fresh one and read that.
        let mut out = cairo::ImageSurface::create(cairo::Format::ARgb32, 2, 1).unwrap();
        {
            let cr = cairo::Context::new(&out).unwrap();
            cr.set_source_surface(&cached, 0.0, 0.0).unwrap();
            cr.paint().unwrap();
        }
        out.flush();
        let data = out.data().expect("the context is dropped");
        let word = u32::from_ne_bytes([data[0], data[1], data[2], data[3]]);
        let pm = |c: u32| (c * 128 + 127) / 255;
        let (a, r, g, b) = (
            word >> 24,
            (word >> 16) & 255,
            (word >> 8) & 255,
            word & 255,
        );
        assert_eq!(a, 128);
        for (got, want) in [(r, pm(200)), (g, pm(100)), (b, pm(50))] {
            assert!(got.abs_diff(want) <= 1, "channel off: got {word:#010x}");
        }
    }

    /// **A dropped texture's entry is pruned by the next miss, and the cache never keeps
    /// the texture alive.** The probe is a weak ref taken before the drop: if the cache
    /// held a strong one, the texture would still upgrade. The prune is observed through
    /// `occupancy`, which does not prune, after a second texture's miss runs it.
    ///
    /// Mutation check (killed): a strong `Texture` in the entry keeps the probe alive and
    /// fails the first assertion; deleting the prune in `cached_surface` leaves the dead
    /// entry counted and fails the last.
    #[gtktest::test]
    fn a_dropped_texture_releases_its_entry() {
        let _warm = settled();
        let (entries_before, _) = occupancy();
        let tex = texture(8, 8, [1, 2, 3, 255]);
        let probe = tex.downgrade();
        cached_surface(&tex).expect("converts");
        assert_eq!(occupancy().0, entries_before + 1, "cached while alive");
        // Made while `tex` is alive, so it cannot reuse its address and find its entry.
        let other = texture(2, 2, [4, 5, 6, 255]);
        drop(tex);
        assert!(
            probe.upgrade().is_none(),
            "the cache must not keep the texture alive"
        );
        cached_surface(&other).expect("converts");
        assert_eq!(
            occupancy().0,
            entries_before + 1,
            "the miss pruned the dead entry and added its own"
        );
    }

    /// **A surface over a quarter of the budget is declined without converting, and nothing
    /// is stored** — the caller paints it through GSK, the pre-cache cost, so one large
    /// sprite cannot evict the small tiles. One just under the cap is cached.
    ///
    /// Mutation check (killed): dropping the size check converts and stores the large
    /// texture, failing all three of its assertions; checking against the whole budget
    /// instead of a quarter of it does the same (the texture is ~8 MiB).
    #[gtktest::test]
    fn a_surface_over_the_cap_is_declined_without_converting() {
        let cap_side = ((super::MAX_CACHED_SURFACE_BYTES / 4) as f64).sqrt() as i32;
        let over = texture(cap_side + 8, cap_side + 8, [0, 0, 0, 255]);
        let _warm = settled();
        let (entries_before, bytes_before) = occupancy();
        let before = conversions();
        assert!(cached_surface(&over).is_none(), "over the cap: declined");
        assert_eq!(conversions(), before, "declined before converting");
        assert_eq!(
            occupancy(),
            (entries_before, bytes_before),
            "nothing stored"
        );
        let under = texture(cap_side - 8, cap_side - 8, [0, 0, 0, 255]);
        assert!(cached_surface(&under).is_some(), "under the cap: cached");
        assert_eq!(occupancy().0, entries_before + 1);
    }
}
