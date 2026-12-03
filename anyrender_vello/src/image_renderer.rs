use anyrender::{ImageRenderer, RenderContext, ResourceId};
use peniko::ImageData;
use rustc_hash::FxHashMap;
use vello::{Renderer as VelloRenderer, RendererOptions, Scene as VelloScene};
use wgpu::TextureUsages;
use wgpu_context::{BufferRenderer, BufferRendererConfig, WGPUContext};

use crate::{DEFAULT_THREADS, VelloScenePainter};

pub struct VelloImageRenderer {
    buffer_renderer: BufferRenderer,
    vello_renderer: VelloRenderer,
    scene: VelloScene,
    texture_handles: FxHashMap<ResourceId, ImageData>,
    /// FTS: a host's drawing over vello's ([`crate::PostPass`]).
    post_pass: Option<crate::PostPass>,
    /// FTS: what a frame starts from (a window's own base colour, for a
    /// frame that matches it); transparent by default.
    base_color: vello::peniko::Color,
}

impl VelloImageRenderer {
    /// Like [`ImageRenderer::new`], but reusing compiled pipelines from a cache
    /// wgpu built earlier. Creating the cache, persisting its data and deciding
    /// when it is stale are all the caller's responsibility.
    pub fn with_pipeline_cache(
        width: u32,
        height: u32,
        pipeline_cache: Option<wgpu::PipelineCache>,
    ) -> Self {
        // Create WGPUContext
        let mut context = WGPUContext::new();

        // Create wgpu_context::BufferRenderer
        let buffer_renderer =
            pollster::block_on(context.create_buffer_renderer(BufferRendererConfig {
                width,
                height,
                // FTS: a host's pass draws into it too.
                usage: TextureUsages::STORAGE_BINDING | TextureUsages::RENDER_ATTACHMENT,
            }))
            .expect("No compatible device found");

        // Create vello::Renderer
        let vello_renderer = VelloRenderer::new(
            buffer_renderer.device(),
            RendererOptions {
                use_cpu: false,
                num_init_threads: DEFAULT_THREADS,
                antialiasing_support: vello::AaSupport::area_only(),
                pipeline_cache,
            },
        )
        .expect("Got non-Send/Sync error from creating renderer");

        Self {
            buffer_renderer,
            vello_renderer,
            scene: VelloScene::new(),
            texture_handles: FxHashMap::default(),
            post_pass: None,
            base_color: vello::peniko::Color::TRANSPARENT,
        }
    }

    /// FTS: a frame drawn and rendered, `pass`'s drawing over it, nothing
    /// read back, and waited for until the GPU has finished it: a window's
    /// frame but for its presenting (a benchmark's frame, whatever is on
    /// the screen).
    pub fn render_unread<F: FnOnce(&mut VelloScenePainter<'_, '_>)>(&mut self, draw_fn: F) {
        draw_fn(&mut VelloScenePainter {
            inner: &mut self.scene,
            renderer: Some(&mut self.vello_renderer),
            device_handle: Some(&self.buffer_renderer.device_handle),
            texture_handles: Some(&mut self.texture_handles),
            texture_views: None,
        });
        let size = self.buffer_renderer.size();
        let target = self.buffer_renderer.target_texture_view();
        self.vello_renderer
            .render_to_texture(
                self.buffer_renderer.device(),
                self.buffer_renderer.queue(),
                &self.scene,
                &target,
                &vello::RenderParams { base_color: self.base_color, width: size.width, height: size.height, antialiasing_method: vello::AaConfig::Area },
            )
            .expect("Got non-Send/Sync error from rendering");
        if let Some(pass) = &mut self.post_pass {
            pass(self.buffer_renderer.device(), self.buffer_renderer.queue(), &target, wgpu::TextureFormat::Rgba8Unorm, (size.width, size.height));
        }
        let _ = self.buffer_renderer.device().poll(wgpu::PollType::wait_indefinitely());
        self.scene.reset();
    }

    /// FTS: start each frame from `color` (a window's base colour: a frame
    /// drawn off screen that matches the window's).
    pub fn set_base_color(&mut self, color: vello::peniko::Color) {
        self.base_color = color;
    }

    /// FTS: draw `pass` over vello's drawing each frame from now on, before
    /// it's read back ([`crate::PostPass`]); none stops it.
    pub fn set_post_pass(&mut self, pass: Option<crate::PostPass>) {
        self.post_pass = pass;
    }
}

impl RenderContext for VelloImageRenderer {}
impl ImageRenderer for VelloImageRenderer {
    type ScenePainter<'a>
        = VelloScenePainter<'a, 'a>
    where
        Self: 'a;

    fn new(width: u32, height: u32) -> Self {
        Self::with_pipeline_cache(width, height, None)
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.buffer_renderer.resize(width, height);
    }

    fn reset(&mut self) {
        self.scene.reset();
    }

    fn render_to_vec<F: FnOnce(&mut Self::ScenePainter<'_>)>(
        &mut self,
        draw_fn: F,
        cpu_buffer: &mut Vec<u8>,
    ) {
        let size = self.buffer_renderer.size();
        cpu_buffer.resize((size.width * size.height * 4) as usize, 0);
        self.render(draw_fn, cpu_buffer);
    }

    fn render<F: FnOnce(&mut Self::ScenePainter<'_>)>(
        &mut self,
        draw_fn: F,
        cpu_buffer: &mut [u8],
    ) {
        draw_fn(&mut VelloScenePainter {
            inner: &mut self.scene,
            renderer: Some(&mut self.vello_renderer),
            device_handle: Some(&self.buffer_renderer.device_handle),
            texture_handles: Some(&mut self.texture_handles),
            texture_views: None,
        });

        for handle in self.texture_handles.values() {
            self.vello_renderer.mark_override_image_dirty(handle);
        }

        let size = self.buffer_renderer.size();
        let target = self.buffer_renderer.target_texture_view();
        self.vello_renderer
            .render_to_texture(
                self.buffer_renderer.device(),
                self.buffer_renderer.queue(),
                &self.scene,
                &target,
                &vello::RenderParams {
                    base_color: self.base_color,
                    width: size.width,
                    height: size.height,
                    antialiasing_method: vello::AaConfig::Area,
                },
            )
            .expect("Got non-Send/Sync error from rendering");
        if let Some(pass) = &mut self.post_pass {
            pass(self.buffer_renderer.device(), self.buffer_renderer.queue(), &target, wgpu::TextureFormat::Rgba8Unorm, (size.width, size.height));
        }

        self.buffer_renderer.copy_texture_to_buffer(cpu_buffer);

        // Empty the Vello scene (memory optimisation)
        self.scene.reset();
    }
}
