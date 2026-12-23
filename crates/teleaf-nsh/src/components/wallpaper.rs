use crate::theme::WALLPAPER_INK;
use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
};

/// Keep the drawing stationary while the virtual list recycles rows. Use the
/// actual pane size so docking details doesn't allocate offscreen columns.
pub fn wallpaper() -> View {
    const SIDE: f32 = 320.;
    let grid = signal((0usize, 0usize));
    let tile = ImageSrc::svg_markup(include_str!("wallpaper.svg"));
    view()
        .absolute()
        .size_full()
        .overflow_hidden()
        .pointer_events(PointerEvents::None)
        .on_layout(move |bounds: &Bounds<Points>| {
            let count = |n: f32| (n / SIDE).ceil().clamp(0., 16.) as usize;
            grid.set((count(bounds.size.width.0), count(bounds.size.height.0)));
        })
        .child(dynamic(move || {
            let (cols, rows) = grid.get();
            view().children((0..cols * rows).map(|i| {
                svg(tile.clone())
                    .absolute()
                    .left(px((i % cols) as f32 * SIDE))
                    .top(px((i / cols) as f32 * SIDE))
                    .w(px(SIDE))
                    .h(px(SIDE))
                    .text_color(WALLPAPER_INK)
            }))
        }))
}
