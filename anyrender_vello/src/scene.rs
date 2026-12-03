use std::sync::Arc;

use anyrender::{Filter, NormalizedCoord, Paint, PaintRef, PaintScene, RenderContext, ResourceId};
use kurbo::{Affine, Rect, Shape, Stroke};
use peniko::{BlendMode, BrushRef, Color, Fill, FontData, ImageBrush, ImageData, StyleRef};
use rustc_hash::FxHashMap;
use vello::Renderer as VelloRenderer;
use wgpu::Texture;
use wgpu_context::DeviceHandle;

pub struct VelloScenePainter<'r, 's> {
    pub(crate) renderer: Option<&'r mut VelloRenderer>,
    pub(crate) device_handle: Option<&'r DeviceHandle>,
    pub(crate) texture_handles: Option<&'r mut FxHashMap<ResourceId, ImageData>>,
    /// FTS: views of the same textures, for the compositor.
    pub(crate) texture_views: Option<&'r mut FxHashMap<ResourceId, wgpu::TextureView>>,
    pub(crate) inner: &'s mut vello::Scene,
}

impl RenderContext for VelloScenePainter<'_, '_> {
    fn try_register_custom_resource(
        &mut self,
        resource: Box<dyn std::any::Any>,
    ) -> Result<ResourceId, anyrender::RegisterResourceError> {
        if let Some(renderer) = &mut self.renderer
            && let Some(texture_handles) = &mut self.texture_handles
        {
            if let Ok(texture) = resource.downcast::<Texture>() {
                let id = ResourceId::new();
                if let Some(views) = &mut self.texture_views {
                    views.insert(
                        id,
                        texture.create_view(&wgpu::TextureViewDescriptor::default()),
                    );
                }
                texture_handles.insert(id, renderer.register_texture(*texture));
                Ok(id)
            } else {
                Err(anyrender::RegisterResourceErrorKind::UnsupportedResourceKind.into())
            }
        } else {
            Err(anyrender::RegisterResourceErrorKind::Unimplemented.into())
        }
    }

    fn unregister_resource(&mut self, resource_id: ResourceId) {
        if let Some(renderer) = &mut self.renderer
            && let Some(texture_handles) = &mut self.texture_handles
            && let Some(handle) = texture_handles.remove(&resource_id)
        {
            renderer.unregister_texture(handle);
        }
        if let Some(views) = &mut self.texture_views {
            views.remove(&resource_id);
        }
    }

    fn renderer_specific_context(&self) -> Option<Box<dyn std::any::Any>> {
        self.device_handle
            .map(|device_handle| Box::new(device_handle.clone()) as _)
    }
}

impl VelloScenePainter<'_, '_> {
    pub fn new<'s>(scene: &'s mut vello::Scene) -> VelloScenePainter<'static, 's> {
        VelloScenePainter {
            renderer: None,
            device_handle: None,
            texture_handles: None,
            texture_views: None,
            inner: scene,
        }
    }
}

/// FTS: whether a recording can be encoded once and its encoding appended
/// from then on: it paints no texture resource or custom paint (those are
/// looked up anew each frame).
fn encodable(commands: &[anyrender::recording::RenderCommand]) -> bool {
    use anyrender::recording::RenderCommand;
    let plain = |paint: &Paint| !matches!(paint, Paint::Resource(_) | Paint::Custom(_));
    commands.iter().all(|command| match command {
        RenderCommand::Fill(fill) => plain(&fill.brush),
        RenderCommand::Stroke(stroke) => plain(&stroke.brush),
        RenderCommand::GlyphRun(run) => plain(&run.brush),
        _ => true,
    })
}

/// FTS: how few commands a shared recording has before it's replayed rather
/// than kept encoded (appending an encoding costs about what encoding a few
/// commands does).
const ENCODED_MIN_COMMANDS: usize = 4;

/// FTS: each shared recording's vello encoding, by the recording (kept while
/// it lives): a recording drawn again (a retained layer, a chunk of a
/// timeline) is appended from its encoding, a copy, not encoded again. One
/// for every thread: a thread that records can encode too ([`encode_shared`]).
#[derive(Default)]
struct Encodings {
    by: FxHashMap<usize, (std::sync::Weak<Vec<anyrender::recording::RenderCommand>>, Arc<vello::Scene>)>,
    /// How many there were after the last sweep for recordings gone.
    swept: usize,
}

static ENCODINGS: std::sync::LazyLock<std::sync::Mutex<Encodings>> = std::sync::LazyLock::new(Default::default);

fn encodings() -> std::sync::MutexGuard<'static, Encodings> {
    ENCODINGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// FTS: `commands`' encoding, kept or made now and kept.
fn encoding_of(commands: &Arc<Vec<anyrender::recording::RenderCommand>>) -> Arc<vello::Scene> {
    let key = Arc::as_ptr(commands) as usize;
    let fresh = |encodings: &Encodings| {
        encodings.by.get(&key).filter(|(weak, _)| std::ptr::eq(weak.as_ptr(), Arc::as_ptr(commands)) && weak.strong_count() > 0).map(|(_, scene)| scene.clone())
    };
    if let Some(scene) = fresh(&encodings()) {
        return scene;
    }
    // Encoded outside the lock: other threads encode theirs meanwhile.
    let mut scene = vello::Scene::new();
    let mut painter = VelloScenePainter::new(&mut scene);
    for command in commands.iter() {
        painter.replay_command(command, Affine::IDENTITY);
    }
    let scene = Arc::new(scene);
    let mut encodings = encodings();
    encodings.by.insert(key, (Arc::downgrade(commands), scene.clone()));
    // Every so often, the encodings of recordings gone dropped.
    if encodings.by.len() > 2 * encodings.swept.max(1024) {
        encodings.by.retain(|_, (weak, _)| weak.strong_count() > 0);
        encodings.swept = encodings.by.len();
    }
    scene
}

/// FTS: encode a shared recording for vello now, on any thread (one that
/// recorded it), so the frame that first draws it only appends it. A
/// recording vello can't keep encoded is left to be drawn as it is.
pub fn encode_shared(commands: &Arc<Vec<anyrender::recording::RenderCommand>>) {
    if commands.len() >= ENCODED_MIN_COMMANDS && encodable(commands) {
        encoding_of(commands);
    }
}

impl PaintScene for VelloScenePainter<'_, '_> {
    fn reset(&mut self) {
        self.inner.reset();
    }

    /// FTS: a shared recording encoded once, the first time it's drawn, and
    /// its encoding appended at `transform` each time after.
    fn append_shared(&mut self, commands: &Arc<Vec<anyrender::recording::RenderCommand>>, transform: Affine) {
        if commands.len() < ENCODED_MIN_COMMANDS || !encodable(commands) {
            for command in commands.iter() {
                self.replay_command(command, transform);
            }
            return;
        }
        let scene = encoding_of(commands);
        self.inner.append(&scene, Some(transform));
    }

    fn push_layer(
        &mut self,
        fill: Fill,
        blend: impl Into<BlendMode>,
        alpha: f32,
        transform: Affine,
        clip: &impl Shape,
        _filter: Option<Arc<Filter>>,
        _backdrop_filter: Option<Arc<Filter>>,
    ) {
        self.inner.push_layer(fill, blend, alpha, transform, clip);
    }

    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
        self.inner.push_clip_layer(fill, transform, clip);
    }

    fn pop_layer(&mut self) {
        self.inner.pop_layer();
    }

    fn stroke<'a>(
        &mut self,
        style: &Stroke,
        transform: Affine,
        paint_ref: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
    ) {
        let paint_ref: PaintRef<'_> = paint_ref.into();
        let brush_ref: BrushRef<'_> = paint_ref.into();
        self.inner
            .stroke(style, transform, brush_ref, brush_transform, shape);
    }

    fn fill<'a>(
        &mut self,
        style: Fill,
        transform: Affine,
        paint: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
    ) {
        let paint: PaintRef<'_> = paint.into();
        let brush_ref: BrushRef<'_> = match paint {
            Paint::Solid(color) => BrushRef::Solid(color),
            Paint::Gradient(gradient) => BrushRef::Gradient(gradient),
            Paint::Image(image) => BrushRef::Image(image),
            Paint::Resource(brush) => {
                let resource_id = brush.image;
                if let Some(texture_handle) = self
                    .texture_handles
                    .as_ref()
                    .and_then(|texture_handles| texture_handles.get(&resource_id))
                {
                    peniko::Brush::Image(ImageBrush {
                        image: texture_handle,
                        sampler: brush.sampler,
                    })
                } else {
                    BrushRef::Solid(Color::TRANSPARENT)
                }
            }
            Paint::Custom(_) => BrushRef::Solid(Color::TRANSPARENT),
        };

        self.inner
            .fill(style, transform, brush_ref, brush_transform, shape);
    }

    fn draw_glyphs<'a, 's: 'a>(
        &'a mut self,
        font: &'a FontData,
        font_size: f32,
        hint: bool,
        normalized_coords: &'a [NormalizedCoord],
        embolden: kurbo::Vec2,
        style: impl Into<StyleRef<'a>>,
        paint: impl Into<PaintRef<'a>>,
        brush_alpha: f32,
        transform: Affine,
        glyph_transform: Option<Affine>,
        glyphs: impl Iterator<Item = anyrender::Glyph>,
    ) {
        self.inner
            .draw_glyphs(font)
            .font_size(font_size)
            .hint(hint)
            .normalized_coords(normalized_coords)
            .font_embolden(vello::FontEmbolden::new(kurbo::Diagonal2::new(
                embolden.x, embolden.y,
            )))
            .brush(paint.into())
            .brush_alpha(brush_alpha)
            .transform(transform)
            .glyph_transform(glyph_transform)
            .draw(
                style,
                glyphs.map(|g: anyrender::Glyph| vello::Glyph {
                    id: g.id,
                    x: g.x,
                    y: g.y,
                }),
            );
    }

    fn draw_box_shadow(
        &mut self,
        transform: Affine,
        rect: Rect,
        brush: Color,
        radius: f64,
        std_dev: f64,
    ) {
        self.inner
            .draw_blurred_rounded_rect(transform, rect, brush, radius, std_dev);
    }
}
