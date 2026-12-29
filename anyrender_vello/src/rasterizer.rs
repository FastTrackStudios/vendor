//! FTS: a widget's scene rendered into a texture of its own.
//!
//! A custom widget that paints a vector scene is part of the page: every
//! frame it moves, the whole page is painted and rasterised again. Rendered
//! into its own texture instead, it can be drawn over the page as a layer
//! (see [`anyrender::composite`]), and a frame where only it moved costs
//! its own small render. [`Rasterizer`] is that texture, the scene replayed
//! into it by vello — resources included: the widget registers its textures
//! (a shader's output) with the rasterizer, which hands vello them.
//!
//! One vello renderer per device is shared by every rasterizer on the
//! thread (a renderer's pipelines and buffers are not small): per device
//! of each instance, as each window has its own.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use anyrender::{PaintScene, RegisterResourceErrorKind, RenderContext, ResourceId};
use kurbo::Affine;
use peniko::{Color, ImageData};
use rustc_hash::FxHashMap;
use vello::{AaConfig, AaSupport, RenderParams, Renderer as VelloRenderer, RendererOptions};
use wgpu_context::DeviceHandle;

use crate::VelloScenePainter;

/// A renderer shared by the rasterizers of one device: the instance and the
/// device it was made on, and the renderer while any rasterizer holds it.
type Shared = (wgpu::Instance, wgpu::Device, Weak<RefCell<VelloRenderer>>);

thread_local! {
    static SHARED: RefCell<Vec<Shared>> = const { RefCell::new(Vec::new()) };
}

/// FTS: the vello renderer for `handle`'s device, made the first time.
///
/// Keyed by the instance as well as the device: wgpu compares devices by
/// their id, which is only unique inside one instance, and each window
/// makes an instance of its own (`WGPUContext`). Keyed by the device
/// alone, a second window's rasterizers got the first window's renderer,
/// and rendering with it panicked in wgpu ("Cannot get non-existent
/// resource BufferId(1,1)") the first frame both windows drew.
fn shared_renderer(handle: &DeviceHandle) -> Option<Rc<RefCell<VelloRenderer>>> {
    SHARED.with(|shared| {
        let mut shared = shared.borrow_mut();
        // A window gone: its renderer went with its last rasterizer.
        shared.retain(|(_, _, renderer)| renderer.strong_count() > 0);
        let found = shared
            .iter()
            .find(|(instance, device, _)| *instance == handle.instance && *device == handle.device)
            .and_then(|(_, _, renderer)| renderer.upgrade());
        if found.is_some() {
            return found;
        }
        let renderer = VelloRenderer::new(
            &handle.device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: None,
                pipeline_cache: None,
            },
        )
        .ok()?;
        let renderer = Rc::new(RefCell::new(renderer));
        shared.push((handle.instance.clone(), handle.device.clone(), Rc::downgrade(&renderer)));
        Some(renderer)
    })
}

/// Renders scenes into a texture of its own; see the module docs.
pub struct Rasterizer {
    device_handle: DeviceHandle,
    renderer: Rc<RefCell<VelloRenderer>>,
    /// Textures the widget registered, as vello knows them.
    textures: FxHashMap<ResourceId, ImageData>,
    target: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    scene: vello::Scene,
    /// FTS: the widget's own GPU drawing over vello's ([`crate::PostPass`]).
    post_pass: Option<crate::PostPass>,
}

impl Rasterizer {
    /// On the device a renderer's `renderer_specific_context` hands over;
    /// `None` for a renderer with no wgpu device.
    #[must_use]
    pub fn new(context: Box<dyn std::any::Any>) -> Option<Self> {
        let device_handle = *context.downcast::<DeviceHandle>().ok()?;
        // FTS: Vello's compute stages need indirect execution (even in its
        // CPU mode, for the raster pass). A device without it (the iOS
        // simulator's Metal) gets no rasteriser, and the widget paints into
        // the page — drawn by whatever renderer the window has.
        let indirect = wgpu::DownlevelFlags::INDIRECT_EXECUTION;
        if !device_handle.adapter.get_downlevel_capabilities().flags.contains(indirect) {
            return None;
        }
        let renderer = shared_renderer(&device_handle)?;
        Some(Self {
            device_handle,
            renderer,
            textures: FxHashMap::default(),
            target: None,
            scene: vello::Scene::new(),
            post_pass: None,
        })
    }

    /// FTS: draw `pass` into the texture after vello's drawing each render
    /// from now on ([`crate::PostPass`]): a widget's instanced primitives.
    pub fn set_post_pass(&mut self, pass: Option<crate::PostPass>) {
        self.post_pass = pass;
    }

    /// Render `scene` into the texture, `size` device pixels; the texture,
    /// and whether it is a new one (first, or resized) to register again.
    pub fn render(
        &mut self,
        scene: anyrender::Scene,
        size: (u32, u32),
    ) -> Option<(wgpu::Texture, bool)> {
        let size = (size.0.max(1), size.1.max(1));
        let fresh = self.target.as_ref().is_none_or(|(_, _, s)| *s != size);
        if fresh {
            let texture = self
                .device_handle
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("anyrender rasterizer"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::STORAGE_BINDING
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC
                        // FTS: a widget's post pass draws into it too.
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.target = Some((texture, view, size));
        }
        // FTS: nothing painted, all of it the post pass's (a mixer's meters):
        // cleared for it, with none of vello's passes over an empty scene.
        if scene.commands.is_empty()
            && scene.shared.is_empty()
            && let Some(pass) = &mut self.post_pass
        {
            let (texture, view, _) = self.target.as_ref()?;
            let DeviceHandle { device, queue, .. } = &self.device_handle;
            clear(device, queue, view);
            pass(
                device,
                queue,
                view,
                wgpu::TextureFormat::Rgba8Unorm,
                size,
            );
            return Some((texture.clone(), fresh));
        }
        let mut renderer = self.renderer.borrow_mut();
        {
            let mut painter = VelloScenePainter {
                renderer: Some(&mut renderer),
                device_handle: Some(&self.device_handle),
                texture_handles: Some(&mut self.textures),
                texture_views: None,
                inner: &mut self.scene,
            };
            painter.append_scene(scene, Affine::IDENTITY);
        }
        for handle in self.textures.values() {
            renderer.mark_override_image_dirty(handle);
        }
        let (texture, view, _) = self.target.as_ref()?;
        let rendered = renderer.render_to_texture(
            &self.device_handle.device,
            &self.device_handle.queue,
            &self.scene,
            view,
            &RenderParams {
                base_color: Color::TRANSPARENT,
                width: size.0,
                height: size.1,
                antialiasing_method: AaConfig::Area,
            },
        );
        self.scene.reset();
        rendered.ok()?;
        drop(renderer);
        if let Some(pass) = &mut self.post_pass {
            pass(&self.device_handle.device, &self.device_handle.queue, view, wgpu::TextureFormat::Rgba8Unorm, size);
        }
        Some((texture.clone(), fresh))
    }
}

/// Nothing left of what `view` held.
fn clear(device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("anyrender rasterizer"),
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("anyrender rasterizer"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    queue.submit([encoder.finish()]);
}

impl RenderContext for Rasterizer {
    fn try_register_custom_resource(
        &mut self,
        resource: Box<dyn std::any::Any>,
    ) -> Result<ResourceId, anyrender::RegisterResourceError> {
        let Ok(texture) = resource.downcast::<wgpu::Texture>() else {
            return Err(RegisterResourceErrorKind::UnsupportedResourceKind.into());
        };
        let id = ResourceId::new();
        self.textures
            .insert(id, self.renderer.borrow_mut().register_texture(*texture));
        Ok(id)
    }

    fn unregister_resource(&mut self, resource_id: ResourceId) {
        if let Some(handle) = self.textures.remove(&resource_id) {
            self.renderer.borrow_mut().unregister_texture(handle);
        }
    }

    fn renderer_specific_context(&self) -> Option<Box<dyn std::any::Any>> {
        Some(Box::new(self.device_handle.clone()))
    }
}

impl Drop for Rasterizer {
    fn drop(&mut self) {
        let mut renderer = self.renderer.borrow_mut();
        for (_, handle) in self.textures.drain() {
            renderer.unregister_texture(handle);
        }
    }
}
