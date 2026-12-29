//! TDD 2.23a-b, 6.9 (BMP): an over-cap header must refuse with `Error::TooLarge`
//! from `Animation::new` and `first_frame` without ever allocating a canvas-sized
//! buffer. Its own binary, for the reason `gif_no_oversized_alloc.rs` gives.

use richimg::{first_frame, Animation, Error, Limits};
use std::sync::Arc;

#[path = "support/bmp.rs"]
mod files;
#[path = "support/mod.rs"]
mod support;

#[global_allocator]
static ALLOCATOR: support::CountingAllocator = support::CountingAllocator;

#[test]
fn the_counting_allocator_observes_a_deliberate_large_allocation() {
    support::assert_the_counter_can_see_a_large_allocation();
}

#[test]
fn oversized_header_refuses_without_allocating_a_canvas_sized_buffer() {
    let limits = Limits::default();
    let bytes: Arc<[u8]> = Arc::from(files::Bmp::new(16_384, 16_384, 24, vec![0; 4]).bytes());

    let info = support::measured_no_canvas_sized_allocation("probe()", || {
        richimg::probe(&bytes, &limits).expect("probe reads headers only")
    });
    assert_eq!((info.width, info.height), (16_384, 16_384));

    let new_result = support::measured_no_canvas_sized_allocation("Animation::new", || {
        Animation::new(Arc::clone(&bytes), &limits)
    });
    assert_eq!(new_result.err(), Some(Error::TooLarge));

    let first_frame_result = support::measured_no_canvas_sized_allocation("first_frame", || {
        first_frame(&bytes, &limits)
    });
    assert_eq!(first_frame_result.err(), Some(Error::TooLarge));
}
