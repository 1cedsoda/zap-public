use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::{Body, Camera, Grid, Items, LayerId, LayerRole, Mesh, MeshId, PickId, Scene, Section};
use wgpu::util::DeviceExt;
use zap_base::color::Rgba;

use crate::render::atlas::Atlas;
use crate::render::camera::{CAMERA_UNIFORM_SIZE, Frame, uniform_bytes};
use crate::render::picks::{Hit, PickTable};
use crate::render::pieces::{Piece, Wanted, wanted};
use crate::render::pipelines::{DEPTH_FORMAT, LAYER_UNIFORM_SIZE, PICK_FORMAT, Pipelines, SAMPLES};
use crate::render::readback;
use crate::render::readback::Pending;
use crate::render::units::{push_f32s, rgba_f32};
use crate::render::{RenderError, Viewport, mesh, tess};

/// Flattening tolerance of curves when none is set: 2.5 µm, below what a board fab resolves.
pub const DEFAULT_TOLERANCE_MM: f32 = 0.0025;

/// An image read back from the GPU: 8-bit sRGB RGBA with straight alpha, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// The pixel at `(x, y)` (from the top left), if inside.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let bytes = self.rgba.get(at..at + 4)?;
        Some([bytes[0], bytes[1], bytes[2], bytes[3]])
    }
}

/// What [`Renderer::prepare`] left out: items (layer, index in the layer) the tessellator failed on. They
/// are not drawn; everything else is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    pub skipped: Vec<(LayerId, usize)>,
    /// How many layers were made into triangles anew; the others kept their buffers.
    pub made: usize,
    /// How many items these layers had to be made of: those of the pieces that changed.
    pub items: usize,
    /// Whether the picks of the whole scene got their numbers anew, which goes over all of them.
    pub is_numbered_anew: bool,
}

/// A pick on its way back from the GPU; see [`Renderer::request_pick`].
#[derive(Debug)]
pub struct PickRequest {
    pending: Pending,
}

impl PickRequest {
    /// The pick once the GPU has delivered it, `None` while it has not: call again on a later frame. The
    /// index read back is resolved against `renderer`'s current scene, so prepare no other scene before
    /// the result arrives.
    pub fn poll(&mut self, renderer: &Renderer) -> Option<Result<Option<Hit>, RenderError>> {
        let bytes = self.pending.poll(&renderer.device)?;
        Some(bytes.map(|bytes| renderer.pick_of(&bytes)))
    }
}

/// An image on its way back from the GPU; see [`Renderer::request_image`].
#[derive(Debug)]
pub struct ImageRequest {
    pending: Pending,
    viewport: Viewport,
    swap_red_blue: bool,
}

impl ImageRequest {
    /// The image once the GPU has delivered it, `None` while it has not: call again on a later frame.
    pub fn poll(&mut self, renderer: &Renderer) -> Option<Result<Image, RenderError>> {
        let rgba = self.pending.poll(&renderer.device)?;
        Some(rgba.map(|rgba| image(rgba, self.viewport, self.swap_red_blue)))
    }
}

fn image(mut rgba: Vec<u8>, viewport: Viewport, swap_red_blue: bool) -> Image {
    if swap_red_blue {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Image {
        width: viewport.width,
        height: viewport.height,
        rgba,
    }
}
/// Draws scenes with one `wgpu` device. Holds the GPU state of the last prepared scene.
///
/// The device normally belongs to the host UI: [`Renderer::new`] takes its device and queue (for egui,
/// `egui_wgpu::RenderState::device`/`queue`), [`Renderer::render`] draws into a texture the host shows, and
/// [`Renderer::encode_into`] records into the host's own command encoder. That is the only mode that works in
/// a browser on WebGL2, where wgpu gets an adapter only from the page's canvas. [`Renderer::headless`]
/// (feature `standalone`, on by default) creates an own device for images, tests and servers.
///
/// Readback ([`Renderer::pick`], [`Renderer::render_image`]) has a request form that is polled once per
/// frame ([`Renderer::request_pick`], [`Renderer::request_image`]), which is what WebGL2 needs; the `async`
/// forms wait for the result and suit native code and WebGPU.
#[derive(Debug)]
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    pipelines: Pipelines,
    camera_buffer: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    tolerance_mm: f32,
    background: Rgba,
    picks: PickTable,
    bodies: Vec<Body>,
    layers: BTreeMap<LayerId, GpuLayer>,
    /// Layer ids bottom to top.
    order: Vec<LayerId>,
    meshes: BTreeMap<MeshId, GpuMesh>,
    /// Where 3D draws `bodies`; `None` until a camera in 3D looks at them where they are now.
    placed: Option<Placed>,
    targets: Option<Targets>,
    pick_targets: Option<PickTargets>,
    /// Device pixels per logical pixel of what is drawn.
    pixel_ratio: f32,
    grid: Option<Grid>,
    mark_origin: bool,
    section: Option<Section>,
    /// The glyphs small text is drawn from; `camera_group` holds its texture.
    atlas: Atlas,
    atlas_sampler: wgpu::Sampler,
    /// Item triangles of earlier preparations (a moved part re-tessellates its own items only).
    tess_cache: tess::TessCache,
}

#[derive(Debug)]
struct GpuLayer {
    /// What the pieces were tessellated from; a layer is looked at closer only when these change.
    items: Items,
    pieces: Vec<Arc<Piece>>,
    color: Rgba,
    visible: bool,
    /// The marks of drills: beside bodies the holes are seen themselves.
    marks_holes: bool,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

#[derive(Debug)]
struct GpuMesh {
    source: Arc<Mesh>,
    /// The vertices in one buffer or more with their counts; `None` until a camera in 3D looks at the scene.
    vertices: Option<Vec<(wgpu::Buffer, u32)>>,
}

#[derive(Debug, Default)]
struct Placed {
    instances: Option<wgpu::Buffer>,
    draws: Vec<(MeshId, Range<u32>)>,
}
/// The multisampled targets of one viewport size, kept between frames; the color is resolved into the
/// caller's view.
#[derive(Clone, Debug)]
struct Targets {
    viewport: Viewport,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

/// The targets of picking, made when something is first picked (2D canvases pick without the GPU).
#[derive(Clone, Debug)]
struct PickTargets {
    viewport: Viewport,
    depth: wgpu::TextureView,
    pick: wgpu::Texture,
    pick_view: wgpu::TextureView,
}

impl Renderer {
    /// A renderer on the caller's device that draws into views of `format` (a surface's format, say).
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Renderer {
        let pipelines = Pipelines::new(&device, format);
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zap-scene camera"),
            size: CAMERA_UNIFORM_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas = Atlas::default();
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zap-scene glyphs"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let camera_group = camera_group(
            &device,
            &queue,
            &pipelines.camera_layout,
            &camera_buffer,
            &atlas,
            &atlas_sampler,
        );
        Renderer {
            device,
            queue,
            format,
            pipelines,
            camera_buffer,
            camera_group,
            tolerance_mm: DEFAULT_TOLERANCE_MM,
            background: Rgba::BLACK,
            picks: PickTable::default(),
            bodies: Vec::new(),
            layers: BTreeMap::new(),
            order: Vec::new(),
            meshes: BTreeMap::new(),
            placed: None,
            targets: None,
            pick_targets: None,
            pixel_ratio: 1.0,
            grid: None,
            mark_origin: false,
            section: None,
            atlas,
            atlas_sampler,
            tess_cache: tess::TessCache::default(),
        }
    }

    /// A renderer on its own device without a window, drawing `Rgba8UnormSrgb`: for images, tests and
    /// servers on native backends and WebGPU. Not in a WebGL2-only browser (no adapter without a canvas):
    /// there, use the UI's device with [`Renderer::new`].
    #[cfg(feature = "standalone")]
    pub async fn headless() -> Result<Renderer, RenderError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
        {
            Ok(adapter) => adapter,
            Err(source) => return Err(RenderError::no_adapter(source)),
        };
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("zap-scene"),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..wgpu::DeviceDescriptor::default()
        };
        let (device, queue) = match adapter.request_device(&descriptor).await {
            Ok(pair) => pair,
            Err(source) => return Err(RenderError::no_device(source)),
        };
        Ok(Renderer::new(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb))
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// The color format of views passed to [`Renderer::render`].
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// How many pixels of the target make one logical pixel (the display's scale factor; 1 for images).
    /// What is sized for the eye follows it: grid lines, stripes, and the size below which text fades out.
    pub fn set_pixel_ratio(&mut self, pixel_ratio: f32) {
        if pixel_ratio > 0.0 && pixel_ratio.is_finite() {
            self.pixel_ratio = pixel_ratio;
        }
    }

    /// Whether the origin of the scene's grid is marked (off for images).
    pub fn set_mark_origin(&mut self, mark: bool) {
        self.mark_origin = mark;
    }

    /// Cuts what an orbit camera shows open at `section`; a plan view is never cut.
    pub fn set_section(&mut self, section: Option<Section>) {
        self.section = section;
    }
    /// Sets the flattening tolerance of curves (mm); takes effect at the next [`Renderer::prepare`], which
    /// then re-tessellates every layer.
    pub fn set_tolerance(&mut self, tolerance_mm: f32) {
        if tolerance_mm > 0.0 && tolerance_mm.is_finite() {
            self.tolerance_mm = tolerance_mm;
            self.layers.clear();
        }
    }

    /// Makes `scene` the one drawn from now on. Pieces of layers whose items and color are unchanged since the last call
    /// keep their buffers; a mesh is uploaded once, when 3D first shows it. All or nothing: on an error the previous scene stays
    /// prepared, unchanged. Items the tessellator fails on are left out and listed in the result; they do not fail the
    /// scene.
    pub fn prepare(&mut self, scene: &Scene) -> Result<Prepared, RenderError> {
        // Everything that can fail runs on copies; the renderer changes only once nothing can fail any
        // more, so an error leaves the previous scene drawn as it was.
        let mut changed: BTreeMap<LayerId, Vec<Wanted<'_>>> = BTreeMap::new();
        for (id, layer) in &scene.layers {
            let before = self.layers.get(id).filter(|gpu| gpu.color == layer.color);
            if before.is_none_or(|gpu| gpu.items != layer.items) {
                let pieces = before.map_or(&[][..], |gpu| &gpu.pieces);
                changed.insert(*id, wanted(layer, pieces));
            }
        }
        // Whoever left the scene keeps an index until somebody new needs one: numbering goes over all that is there, and
        // while a part is dragged a mark comes and goes with every move.
        let same_hits = self.bodies.len() == scene.bodies.len()
            && self
                .bodies
                .iter()
                .zip(&scene.bodies)
                .all(|(a, b)| Hit::of(a) == Hit::of(b));
        let is_numbered = |pick: &PickId| self.picks.has(Hit::from(*pick));
        let mut missing = changed.values().flatten().filter_map(|piece| match piece {
            Wanted::Missing { picks, .. } => Some(picks),
            Wanted::Kept(_) => None,
        });
        let same_picks = same_hits && missing.all(|picks| picks.iter().all(is_numbered));
        let new_picks = (!same_picks).then(|| {
            let body_picks: BTreeSet<Hit> = scene.bodies.iter().filter_map(Hit::of).collect();
            let mut live = body_picks;
            for id in scene.layers.keys() {
                let picks: Vec<&BTreeSet<PickId>> = match (changed.get(id), self.layers.get(id)) {
                    (Some(pieces), _) => pieces.iter().map(Wanted::picks).collect(),
                    (None, Some(gpu)) => gpu.pieces.iter().map(|piece| &piece.picks).collect(),
                    (None, None) => Vec::new(),
                };
                live.extend(picks.into_iter().flatten().copied().map(Hit::from));
            }
            let mut picks = self.picks.clone();
            picks.sync(&live);
            picks
        });
        let picks = new_picks.as_ref().unwrap_or(&self.picks);

        let mut fresh: BTreeMap<LayerId, GpuLayer> = BTreeMap::new();
        let mut items = 0;
        for (id, layer) in &scene.layers {
            let Some(of_layer) = changed.remove(id) else {
                continue;
            };
            let mut pieces = Vec::with_capacity(of_layer.len());
            for piece in of_layer {
                let (runs, of_piece) = match piece {
                    Wanted::Kept(piece) => {
                        pieces.push(piece);
                        continue;
                    }
                    Wanted::Missing { runs, picks } => (runs, picks),
                };
                let made = tess::tessellate_layer_cached(
                    runs.iter().flat_map(|run| run.iter()),
                    layer.color,
                    self.tolerance_mm,
                    &|pick| picks.index(pick.into()),
                    &mut self.tess_cache,
                    &mut self.atlas,
                );
                let piece = Piece::upload(&self.device, runs, of_piece, made)?;
                items += piece.count;
                pieces.push(Arc::new(piece));
            }
            fresh.insert(*id, self.gpu_layer(layer.items.clone(), pieces, layer.color));
        }

        if self.atlas.take_changed() {
            self.camera_group = camera_group(
                &self.device,
                &self.queue,
                &self.pipelines.camera_layout,
                &self.camera_buffer,
                &self.atlas,
                &self.atlas_sampler,
            );
        }
        // Commit.
        let is_numbered_anew = new_picks.is_some();
        let same_meshes = self.meshes.len() == scene.meshes.len()
            && self.meshes.keys().zip(scene.meshes.keys()).all(|(a, b)| a == b);
        if is_numbered_anew || !same_meshes || self.bodies != scene.bodies {
            self.bodies.clone_from(&scene.bodies);
            self.placed = None;
        }
        self.background = scene.background;
        self.grid = scene.grid;
        if let Some(picks) = new_picks {
            self.picks = picks;
        }
        let made = fresh.len();
        self.layers.retain(|id, _| scene.layers.contains_key(id));
        self.layers.extend(fresh);
        let mut skipped = Vec::new();
        for (id, layer) in &scene.layers {
            if let Some(gpu) = self.layers.get_mut(id) {
                gpu.visible = layer.visible;
                gpu.marks_holes = matches!(layer.role, LayerRole::DrillPlated | LayerRole::DrillUnplated);
                let mut first = 0;
                for piece in &gpu.pieces {
                    skipped.extend(piece.skipped.iter().map(|item| (*id, first + item)));
                    first += piece.count;
                }
                let mut params = Vec::with_capacity(LAYER_UNIFORM_SIZE as usize);
                let dim = f32::from(layer.dim) / 255.0;
                push_f32s(&mut params, &[layer.elevation.to_mm_f64() as f32, dim, 0.0, 0.0]);
                push_f32s(&mut params, &rgba_f32(scene.background));
                self.queue.write_buffer(&gpu.params, 0, &params);
            }
        }
        self.order = scene.draw_order().into_iter().map(|(id, _)| id).collect();
        self.meshes.retain(|id, _| scene.meshes.contains_key(id));
        for (id, source) in &scene.meshes {
            self.meshes.entry(*id).or_insert_with(|| GpuMesh {
                source: Arc::clone(source),
                vertices: None,
            });
        }
        let shown = self.layers.values().flat_map(|gpu| &gpu.pieces);
        self.tess_cache.sweep(shown.map(|piece| piece.count).sum());
        Ok(Prepared {
            skipped,
            made,
            items,
            is_numbered_anew,
        })
    }

    fn gpu_layer(&self, items: Items, pieces: Vec<Arc<Piece>>, color: Rgba) -> GpuLayer {
        let params = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zap-scene layer params"),
            size: LAYER_UNIFORM_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zap-scene layer"),
            layout: &self.pipelines.layer_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            }],
        });
        GpuLayer {
            items,
            pieces,
            color,
            visible: true,
            marks_holes: false,
            params,
            group,
        }
    }

    /// Draws the prepared scene into `target`, a view of [`Renderer::format`] and of `viewport`'s size, and
    /// submits it on the renderer's queue.
    pub fn render(
        &mut self,
        camera: &Camera,
        target: &wgpu::TextureView,
        viewport: Viewport,
    ) -> Result<(), RenderError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zap-scene frame"),
            });
        self.encode_into(&mut encoder, camera, target, viewport)?;
        self.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Records drawing the prepared scene into `target` (a view of [`Renderer::format`] and of
    /// `viewport`'s size) on the host's `encoder`; the host submits it. The camera is written through the
    /// queue, which applies it before the next submission, so submit before encoding another camera.
    pub fn encode_into(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Camera,
        target: &wgpu::TextureView,
        viewport: Viewport,
    ) -> Result<(), RenderError> {
        if viewport.is_empty() {
            return Err(RenderError::empty_viewport());
        }
        self.place(camera)?;
        self.write_camera(camera, viewport, false);
        let targets = self.targets(viewport);
        let attachment = wgpu::RenderPassColorAttachment {
            view: &targets.color,
            depth_slice: None,
            resolve_target: Some(target),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(self.clear_color()),
                store: wgpu::StoreOp::Discard,
            },
        };
        self.encode(encoder, camera, attachment, &targets.depth, false);
        Ok(())
    }

    /// Draws the prepared scene offscreen and starts reading it back; poll the request once per frame.
    /// Works on every backend, WebGL2 included.
    pub fn request_image(
        &mut self,
        camera: &Camera,
        viewport: Viewport,
    ) -> Result<ImageRequest, RenderError> {
        let swap_red_blue = match self.format {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            _ => return Err(RenderError::unsupported_format()),
        };
        if viewport.is_empty() {
            return Err(RenderError::empty_viewport());
        }
        let texture = texture(
            &self.device,
            "zap-scene image",
            viewport,
            self.format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            1,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.render(camera, &view, viewport)?;
        let pending = readback::start(
            &self.device,
            &self.queue,
            &texture,
            (0, 0),
            (viewport.width, viewport.height),
            4,
        );
        Ok(ImageRequest {
            pending,
            viewport,
            swap_red_blue,
        })
    }

    /// Draws the prepared scene offscreen and reads it back. Waits for the GPU: native backends and
    /// WebGPU; on WebGL2 use [`Renderer::request_image`].
    pub async fn render_image(&mut self, camera: &Camera, viewport: Viewport) -> Result<Image, RenderError> {
        let ImageRequest {
            pending,
            viewport,
            swap_red_blue,
        } = self.request_image(camera, viewport)?;
        let rgba = pending.wait(&self.device).await?;
        Ok(image(rgba, viewport, swap_red_blue))
    }

    /// Starts finding what is drawn at pixel `(x, y)` (from the top left); poll the request once per
    /// frame. Works on every backend, WebGL2 included.
    pub fn request_pick(
        &mut self,
        camera: &Camera,
        viewport: Viewport,
        x: u32,
        y: u32,
    ) -> Result<PickRequest, RenderError> {
        if viewport.is_empty() {
            return Err(RenderError::empty_viewport());
        }
        if x >= viewport.width || y >= viewport.height {
            return Err(RenderError::outside_viewport(x, y));
        }
        self.place(camera)?;
        self.write_camera(camera, viewport, true);
        let targets = self.pick_targets(viewport);
        let attachment = wgpu::RenderPassColorAttachment {
            view: &targets.pick_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zap-scene pick"),
            });
        self.encode(&mut encoder, camera, attachment, &targets.depth, true);
        self.queue.submit([encoder.finish()]);
        let pending = readback::start(&self.device, &self.queue, &targets.pick, (x, y), (1, 1), 4);
        Ok(PickRequest { pending })
    }

    /// What is drawn at pixel `(x, y)` (from the top left) of the prepared scene seen by `camera`: the
    /// topmost item or body with a pick id, `None` where nothing pickable is visible. Waits for the GPU:
    /// native backends and WebGPU; on WebGL2 use [`Renderer::request_pick`].
    pub async fn pick(
        &mut self,
        camera: &Camera,
        viewport: Viewport,
        x: u32,
        y: u32,
    ) -> Result<Option<PickId>, RenderError> {
        let PickRequest { pending } = self.request_pick(camera, viewport, x, y)?;
        let bytes = pending.wait(&self.device).await?;
        Ok(self.pick_of(&bytes).map(|hit| hit.pick))
    }

    /// What an `R32Uint` pixel read back (little-endian, as wgpu lays out texels).
    fn pick_of(&self, bytes: &[u8]) -> Option<Hit> {
        let index = match bytes {
            [a, b, c, d] => u32::from_le_bytes([*a, *b, *c, *d]),
            _ => 0,
        };
        self.picks.id(index)
    }

    /// Has what `camera` draws on the GPU: nothing but 3D shows bodies, so only it pays for them.
    fn place(&mut self, camera: &Camera) -> Result<(), RenderError> {
        if !matches!(camera, Camera::Orbit(_)) {
            return Ok(());
        }
        let most = self.device.limits().max_buffer_size;
        if self.placed.is_none() {
            self.placed = Some(self.placed_bodies(most)?);
        }
        for (id, _) in self.placed.iter().flat_map(|p| &p.draws) {
            let Some(mesh) = self.meshes.get_mut(id).filter(|m| m.vertices.is_none()) else {
                continue;
            };
            let upload = |piece: mesh::FlatMesh| {
                let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("zap-scene mesh"),
                    contents: &piece.bytes,
                    usage: wgpu::BufferUsages::VERTEX,
                });
                (buffer, piece.vertex_count)
            };
            mesh.vertices = Some(mesh::flatten(&mesh.source, most).map(upload).collect());
        }
        Ok(())
    }

    fn placed_bodies(&self, most: u64) -> Result<Placed, RenderError> {
        let mut by_mesh: BTreeMap<MeshId, Vec<&Body>> = BTreeMap::new();
        for body in self.bodies.iter().filter(|body| body.visible) {
            if self.meshes.contains_key(&body.mesh) {
                by_mesh.entry(body.mesh).or_default().push(body);
            }
        }
        let mut bytes = Vec::new();
        let mut draws = Vec::new();
        let mut first = 0u32;
        for (id, bodies) in by_mesh {
            for body in &bodies {
                let pick = Hit::of(body).map_or(0, |hit| self.picks.index(hit));
                mesh::push_instance(&mut bytes, body, pick);
            }
            let count = u32::try_from(bodies.len()).ok();
            let Some(last) = count.and_then(|count| first.checked_add(count)) else {
                return Err(RenderError::too_large());
            };
            draws.push((id, first..last));
            first = last;
        }
        if bytes.len() as u64 > most {
            return Err(RenderError::too_large());
        }
        let instances = (!bytes.is_empty()).then(|| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("zap-scene instances"),
                contents: &bytes,
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        Ok(Placed { instances, draws })
    }
    fn write_camera(&self, camera: &Camera, viewport: Viewport, pick: bool) {
        let bytes = uniform_bytes(&Frame {
            camera,
            viewport,
            pixel_ratio: self.pixel_ratio,
            linearize: self.format.remove_srgb_suffix() != self.format,
            pick,
            grid: self.grid.as_ref(),
            mark_origin: self.mark_origin,
            section: self.section,
        });
        self.queue.write_buffer(&self.camera_buffer, 0, &bytes);
    }

    fn targets(&mut self, viewport: Viewport) -> Targets {
        if let Some(targets) = &self.targets
            && targets.viewport == viewport
        {
            return targets.clone();
        }
        let target = |label, format| {
            texture(
                &self.device,
                label,
                viewport,
                format,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                SAMPLES,
            )
            .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let targets = Targets {
            viewport,
            color: target("zap-scene color", self.format),
            depth: target("zap-scene depth", DEPTH_FORMAT),
        };
        self.targets = Some(targets.clone());
        targets
    }

    fn pick_targets(&mut self, viewport: Viewport) -> PickTargets {
        if let Some(targets) = &self.pick_targets
            && targets.viewport == viewport
        {
            return targets.clone();
        }
        let depth = texture(
            &self.device,
            "zap-scene pick depth",
            viewport,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            1,
        )
        .create_view(&wgpu::TextureViewDescriptor::default());
        let pick = texture(
            &self.device,
            "zap-scene pick",
            viewport,
            PICK_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            1,
        );
        let pick_view = pick.create_view(&wgpu::TextureViewDescriptor::default());
        let targets = PickTargets {
            viewport,
            depth,
            pick,
            pick_view,
        };
        self.pick_targets = Some(targets.clone());
        targets
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Camera,
        attachment: wgpu::RenderPassColorAttachment<'_>,
        depth: &wgpu::TextureView,
        pick: bool,
    ) {
        let three_d = matches!(camera, Camera::Orbit(_));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if pick { "zap-scene pick" } else { "zap-scene color" }),
            color_attachments: &[Some(attachment)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.camera_group, &[]);
        // Opaque bodies first, so translucent layers blend over them.
        if three_d
            && let Some(placed) = &self.placed
            && let Some(instances) = &placed.instances
        {
            pass.set_pipeline(self.pipelines.mesh.get(pick));
            pass.set_vertex_buffer(1, instances.slice(..));
            for (id, range) in &placed.draws {
                let pieces = self.meshes.get(id).and_then(|m| m.vertices.as_ref());
                for (vertices, count) in pieces.into_iter().flatten() {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.draw(0..*count, range.clone());
                }
            }
        }

        if !three_d && !pick && self.grid.is_some() {
            pass.set_pipeline(&self.pipelines.grid);
            pass.draw(0..3, 0..1);
        }
        let flat = if three_d {
            &self.pipelines.flat_3d
        } else {
            &self.pipelines.flat_2d
        };
        pass.set_pipeline(flat.get(pick));
        let holes_are_seen = three_d && self.bodies.iter().any(|body| body.visible);
        for id in &self.order {
            let Some(layer) = self.layers.get(id).filter(|layer| layer.visible) else {
                continue;
            };
            if holes_are_seen && layer.marks_holes {
                continue;
            }
            pass.set_bind_group(1, &layer.group, &[]);
            for piece in &layer.pieces {
                let Some((vertices, indices, count)) = &piece.geometry else {
                    continue;
                };
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..*count, 0, 0..1);
            }
        }
    }

    /// The background as the clear value: wgpu takes clear colors in the target's encoding, linear for sRGB
    /// formats.
    fn clear_color(&self) -> wgpu::Color {
        let linearize = self.format.remove_srgb_suffix() != self.format;
        let channel = |c: u8| {
            let c = f64::from(c) / 255.0;
            if !linearize {
                c
            } else if c <= 0.04045 {
                c / 12.92
            } else {
                zap_base::num::math::pow((c + 0.055) / 1.055, 2.4)
            }
        };
        let Rgba { r, g, b, a } = self.background;
        wgpu::Color {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: f64::from(a) / 255.0,
        }
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    viewport: Viewport,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    samples: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: viewport.width,
            height: viewport.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Group 0: the camera uniform and the glyph atlas as it is now.
fn camera_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    atlas: &Atlas,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let levels = atlas.levels();
    let size = |width, height| wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let (width, height) = levels.first().map_or((1, 1), |l| (l.width, l.height));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("zap-scene glyphs"),
        size: size(width, height),
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (mip_level, level) in (0u32..).zip(&levels) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &level.coverage,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(level.width),
                rows_per_image: Some(level.height),
            },
            size(level.width, level.height),
        );
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("zap-scene camera"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
