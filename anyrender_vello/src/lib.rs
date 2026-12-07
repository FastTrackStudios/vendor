//! A [`vello`] backend for the [`anyrender`] 2D drawing abstraction

mod compositor;
#[cfg(not(target_arch = "wasm32"))]
mod image_renderer;
#[cfg(not(target_arch = "wasm32"))]
mod rasterizer;
mod scene;
mod window_renderer;

#[cfg(not(target_arch = "wasm32"))]
pub use image_renderer::VelloImageRenderer;
#[cfg(not(target_arch = "wasm32"))]
pub use rasterizer::Rasterizer;
pub use scene::{VelloScenePainter, encode_shared};
pub use wgpu_context::DeviceHandle;
pub use window_renderer::{FrameGrab, PostPass, VelloRendererOptions, VelloWindowRenderer};

pub use wgpu;

use std::num::NonZeroUsize;

#[cfg(target_os = "macos")]
const DEFAULT_THREADS: Option<NonZeroUsize> = NonZeroUsize::new(1);
#[cfg(not(target_os = "macos"))]
const DEFAULT_THREADS: Option<NonZeroUsize> = None;
