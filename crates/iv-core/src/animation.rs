use std::num::NonZeroU32;
use std::sync::Arc;

use crate::PixelBuffer;

/// One fully composited frame; every frame of an animation has the same size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationFrame {
    pub buffer: Arc<PixelBuffer>,
    /// Time on screen, never 0 (the codec applies its delay floor).
    pub delay_ms: u32,
}

/// The frames of an animated image, at least two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Animation {
    pub frames: Vec<AnimationFrame>,
    /// Total number of times the whole animation is played; `None` is forever.
    pub plays: Option<NonZeroU32>,
}
