//! The room inside the window's frame. On Linux a window may draw its own frame: the viewport
//! then includes its shadow and border, which nothing of the program can be laid on.

use gpui_kit::component::window_paddings;
use gpui_kit::{Decorations, Pixels, Window, px};

/// The line the frame draws on a side that is not against a screen edge.
const BORDER: f32 = 1.;

/// Width of what can be seen: the viewport's, less the frame's sides.
pub(crate) fn content_width(window: &Window) -> Pixels {
    let viewport = window.viewport_size().width;
    let Decorations::Client { tiling } = window.window_decorations() else { return viewport };
    let padding = window_paddings(window);
    inside(viewport, [(padding.left, tiling.left), (padding.right, tiling.right)])
}

/// Whether the title bar draws no window buttons: on Linux, where the system frames the window
/// itself. Windows reports the same decorations and still has the bar draw them.
pub(crate) fn system_draws_the_buttons(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server)
}

/// `sides` are a padding and whether the side is tiled.
fn inside(viewport: Pixels, sides: [(Pixels, bool); 2]) -> Pixels {
    sides.into_iter().fold(viewport, |width, (padding, tiled)| width - padding - px(if tiled { 0. } else { BORDER }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shadow_and_a_border_take_from_each_free_side() {
        let free = (px(20.), false);
        let tiled = (px(0.), true);
        assert_eq!(inside(px(1100.), [free, free]), px(1058.));
        assert_eq!(inside(px(1100.), [tiled, free]), px(1079.));
        assert_eq!(inside(px(1100.), [tiled, tiled]), px(1100.));
    }
}
