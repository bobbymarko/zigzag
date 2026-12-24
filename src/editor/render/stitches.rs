//! The stitches drawn on any wgpu device (WGSL: Metal on the Mac and the
//! iPad, Vulkan or DX12 elsewhere): the frames `editor::stitches` plans.
//! The studio's OpenGL renderer (`gpu/opengl.rs`) draws the same, shader
//! for shader.
//!
//! Per draw, the uniforms the GL renderer sets one by one are an 80-byte
//! slot in a uniform buffer, picked with a dynamic offset; the quad's
//! corner comes from the vertex index.

use super::wgpu;
use crate::editor::stitches::{
    Cmd, FrameDraw, MATERIAL_LEVELS, MATERIAL_SIZE, Store, bench, bytes, thread_material,
};
use std::num::NonZeroU64;
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct U {
    lin: vec4<f32>,
    color: vec4<f32>,
    origin: vec2<f32>,
    size: vec2<f32>,
    hw: f32,
    aa: f32,
    px: f32,
    shade: f32,
    fade: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;

// The target takes linear values (an sRGB format): egui prefers not.
override LINEAR: bool = false;

// The quad's corner: which end of the segment (0 or 1), which side (±1).
fn corner(i: u32) -> vec2<f32> {
    return vec2<f32>(f32(i >> 1u), f32(i & 1u) * 2.0 - 1.0);
}

fn to_canvas(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(u.lin.x * p.x + u.lin.z * p.y, u.lin.y * p.x + u.lin.w * p.y) + u.origin;
}

fn to_clip(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / u.size.x * 2.0 - 1.0, 1.0 - p.y / u.size.y * 2.0, 0.0, 1.0);
}

fn linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c < vec3<f32>(0.04045));
}

fn out_color(c: vec3<f32>, a: f32) -> vec4<f32> {
    // Stitches still to sew: faded toward the fabric's color.
    var rgb = mix(c, u.fade.rgb, u.fade.a);
    if LINEAR {
        rgb = linear(rgb);
    }
    return vec4<f32>(rgb * a, a);
}

struct SegOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) t: f32,
    @location(1) s: f32,
    @location(2) @interpolate(flat) len: f32,
};

@vertex
fn seg_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec2<f32>, @location(1) b: vec2<f32>) -> SegOut {
    let cr = corner(vi);
    let end = cr.x;
    let side = cr.y;
    let sa = to_canvas(a);
    let sb = to_canvas(b);
    let d = sb - sa;
    let len = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / max(len, 1e-5), len > 1e-5);
    let n = vec2<f32>(-dir.y, dir.x);
    // Each stitch a little shorter than its span, so the needle points
    // show between them (thread only); half a pixel past that for the
    // feathered ends.
    let inset = u.shade * min((u.hw - 0.5 * u.px) * 0.6, len * 0.2);
    let along = end * 2.0 - 1.0;
    let p = mix(sa, sb, end) + dir * (along * (0.5 * u.px - inset)) + n * (u.hw * side);
    var o: SegOut;
    o.pos = to_clip(p);
    o.t = side;
    o.len = len - 2.0 * inset;
    o.s = end * (o.len + u.px) - 0.5 * u.px;
    return o;
}

@fragment
fn seg_fs(i: SegOut) -> @location(0) vec4<f32> {
    let t = abs(i.t);
    var a = (1.0 - smoothstep(1.0 - u.aa, 1.0, t)) * u.color.a;
    // Feathered ends, one pixel wide, centered on the stitch's end.
    a *= smoothstep(-0.5 * u.px, 0.5 * u.px, i.s) * smoothstep(-0.5 * u.px, 0.5 * u.px, i.len - i.s);
    var c = u.color.rgb;
    // The painter's thread: a darker line at full width, the color at
    // 72% of it, and a lighter line 22% wide (at least 0.8 pt) along its
    // middle, over the middle 70% of the stitch.
    // (Not toward the light: rows of a fill overlap, and which of two
    // covers the other's edge comes of the order they were sewn in. Were the
    // two edges unlike, rows sewn upward would look unlike rows sewn
    // downward, and a fill sewn in halves would show where they meet.)
    let edge = smoothstep(0.72 - u.aa, 0.72 + u.aa, t);
    c = mix(c, c * 0.5, edge * u.shade);
    let hw = max(0.22, 0.4 / u.hw);
    var hi = 1.0 - smoothstep(hw - u.aa, hw + u.aa, t);
    let safe_len = max(i.len, 1e-3);
    let along = i.s / safe_len;
    hi *= smoothstep(0.15 - u.px / safe_len, 0.15, along) * (1.0 - smoothstep(0.85, 0.85 + u.px / safe_len, along));
    c = mix(c, mix(u.color.rgb, vec3<f32>(1.0), 0.45), hi * u.shade * (1.0 - edge));
    return out_color(c, a);
}

struct PtOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn pt_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec2<f32>) -> PtOut {
    let cr = corner(vi);
    let c = vec2<f32>(cr.x * 2.0 - 1.0, cr.y);
    var o: PtOut;
    o.pos = to_clip(to_canvas(a) + c * u.hw);
    o.uv = c;
    return o;
}

@fragment
fn pt_fs(i: PtOut) -> @location(0) vec4<f32> {
    let d = length(i.uv);
    let a = (1.0 - smoothstep(1.0 - u.aa, 1.0, d)) * u.color.a;
    return out_color(u.color.rgb, a);
}
"#;

/// The Realistic look: its own module (the shared one with this added),
/// so a device that rejects it still draws Simple.
const REAL_SHADER: &str = r#"
@group(1) @binding(0) var material: texture_2d<f32>;
@group(1) @binding(1) var material_sampler: sampler;

struct RealOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) t: f32,
    @location(1) s: f32,
    @location(2) @interpolate(flat) len: f32,
    @location(3) @interpolate(flat) seed: f32,
    @location(4) @interpolate(flat) light: f32,
    @location(5) @interpolate(flat) row: f32,
};

@vertex
fn real_vs(@builtin(vertex_index) vi: u32, @location(0) a: vec2<f32>, @location(1) b: vec2<f32>) -> RealOut {
    let cr = corner(vi);
    let end = cr.x;
    let side = cr.y;
    let reverse = a.x > b.x || (a.x == b.x && a.y > b.y);
    let sa = to_canvas(select(a, b, reverse));
    let sb = to_canvas(select(b, a, reverse));
    let d = sb - sa;
    let len = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / max(len, 1e-5), len > 1e-5);
    let n = vec2<f32>(-dir.y, dir.x);
    let pad = u.hw;
    let along = mix(-0.5*u.px,len+0.5*u.px,end);
    let p = sa + dir * along + n * (pad * side);
    var o: RealOut;
    o.pos = to_clip(p);
    o.t = pad * side / max(u.hw - 0.5 * u.px, 1e-4);
    o.len = len / u.px;
    o.s = along / u.px;
    o.seed = fract(dot(min(a, b), vec2<f32>(0.071, 0.113)));
    o.light = dot(n, vec2<f32>(-0.32, -0.48));
    o.row = select(1.0, 0.93, reverse);
    return o;
}

@fragment
fn real_fs(i: RealOut) -> @location(0) vec4<f32> {
    let radius = max(u.hw/u.px-0.5,1e-4);
    let x = clamp(i.t,-1.0,1.0);
    let crown = 1.0-x*x;
    let detail = u.shade;
    let end_dist = min(i.s,i.len-i.s);
    let lod = u.aa;
    // Half a pixel past the end: two stitches meeting at a needle point
    // each cover the pixel there whole, not half (two halves blended one
    // over the other leave a quarter, a faint line across a row).
    let cap = clamp(min(i.len,end_dist+1.0),0.0,1.0);
    var alpha = clamp(min(2.0*radius,(1.0-abs(i.t))*radius+0.5),0.0,1.0);
    var relief = 1.0;
    var end_light = mix(1.0,2.0*i.row-1.0,lod);
    // Uniform condition: all fragments of this draw have the same LOD.
    if detail > 0.0 {
        let yarn = textureSample(material,material_sampler,vec2<f32>(i.s/(9.0*radius)+0.15*i.seed,x*0.5+0.5));
        relief = mix(1.0,0.80+0.28*clamp((yarn.r-0.70)/0.28,0.0,1.0),detail);
        // The tip narrows to the middle 60% of the thread, not to a
        // point: where two stitches of a row meet at a needle point, a
        // pointed end would leave a slit of fabric across the row that the
        // rows beside it don't cover (in a fill they overlap only its edges).
        let tip = 0.8*clamp(1.0-end_dist/max(min(radius*0.65,i.len*0.4),1e-4),0.0,1.0);
        let roundness = 1.0-smoothstep(0.88,1.0,x*x+tip*tip);
        alpha *= mix(1.0,yarn.g*roundness,detail);
        // The dip into the fabric is a few thread widths long, however
        // long the stitch: a long satin stitch stays bright between its ends.
        let body = smoothstep(0.0,max(min(radius*3.0,i.len*0.5),1e-4),end_dist);
        end_light = mix(end_light,(0.60+0.40*body)*i.row,detail);
    }
    // The light across the thread from the top left, on its middle only:
    // a row's edges can be under the rows beside it, which edge by the
    // order they were sewn in, so both edges are shaded alike (or a fill
    // sewn in halves shows a line where they meet).
    let side_light = 1.0-smoothstep(0.05,0.2,abs(x));
    let light = (mix(0.63,0.76,detail)+mix(0.43,0.30,detail)*crown+0.20*x*side_light*i.light)*relief;
    let sheen = crown*(0.24+0.18*detail)*relief*relief;
    let dye = u.color.rgb;
    // A dark thread has little of its own color to brighten: a faint
    // neutral sheen keeps its stitches apart. A mid or light one is unchanged.
    let dark = 1.0-dot(dye,vec3<f32>(0.299,0.587,0.114));
    let luster = min(dye*1.45+vec3<f32>(0.035+0.16*dark*dark*dark*dark),vec3<f32>(1.0));
    let c = mix(dye,mix(dye*light,luster,sheen)*end_light,lod);
    let a = alpha*cap*u.color.a*select(0.0,1.0,i.len>=1e-5);
    return out_color(c,a);
}
"#;

/// One draw's uniforms, as the shader's `U`.
const SLOT: u64 = 80;

/// The stitches drawn on a wgpu device: pipelines, the thread material,
/// the blocks' buffers ([`Store`]) and per-frame uniforms.
pub struct StitchRenderer {
    segs: wgpu::RenderPipeline,
    /// The Realistic look's pipeline and its yarn materials (general,
    /// satin). None where they wouldn't build: Simple draws instead.
    realistic: Option<(wgpu::RenderPipeline, [wgpu::BindGroup; 2])>,
    pts: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// Bytes between slots (the device's uniform offset alignment).
    stride: u64,
    /// Uniform buffers, one per paint callback in a frame (usually one).
    uniforms: Vec<Uniforms>,
    /// The next of `uniforms` a callback takes this frame.
    next: usize,
    /// Scratch buffer for uniform uploads, reused across frames.
    scratch: Vec<f32>,
    pub store: Store<WgBufs>,
    timer: Option<Timer>,
}

struct Uniforms {
    buf: wgpu::Buffer,
    group: wgpu::BindGroup,
    slots: u64,
}

/// One block's buffers.
pub struct WgBufs {
    segs: Option<wgpu::Buffer>,
    pts: Option<wgpu::Buffer>,
}

/// Wait for a future that wgpu resolves at once on native backends.
fn now<T>(f: impl std::future::Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

impl StitchRenderer {
    /// Build the pipelines for `target_format` textures. Err: the shader
    /// won't build here.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, target_format: wgpu::TextureFormat) -> Result<Self, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stitches"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stitches"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(SLOT),
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("stitches"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let linear = [("LINEAR", if target_format.is_srgb() { 1.0 } else { 0.0 })];
        let pipeline = |module: &wgpu::ShaderModule,
                        layout: &wgpu::PipelineLayout,
                        vs: &str,
                        fs: &str,
                        stride: u64,
                        attrs: &[wgpu::VertexAttribute]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("stitches"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: attrs,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &linear,
                        ..Default::default()
                    },
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
                        // Premultiplied, as egui's own.
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &linear,
                        ..Default::default()
                    },
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let segs = pipeline(
            &module,
            &pipeline_layout,
            "seg_vs",
            "seg_fs",
            16,
            &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
        );
        let pts = pipeline(
            &module,
            &pipeline_layout,
            "pt_vs",
            "pt_fs",
            8,
            &wgpu::vertex_attr_array![0 => Float32x2],
        );
        // The Realistic look, in a scope of its own: where it won't build,
        // Simple draws (`realistic` None) rather than none of this.
        // (Both kinds of error: a driver that won't take the shader says
        // so as an internal one, when the pipeline is made.)
        let real_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let real_inner = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let real_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("realistic stitches"),
            source: wgpu::ShaderSource::Wgsl(format!("{SHADER}{REAL_SHADER}").into()),
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("thread material"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let [width,height] = MATERIAL_SIZE;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default()
        });
        let material = [false, true].map(|satin| {
            let texture = device.create_texture_with_data(queue, &wgpu::TextureDescriptor {
                label: Some("thread material"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: MATERIAL_LEVELS, sample_count: 1,
                dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rg8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
            }, wgpu::util::TextureDataOrder::LayerMajor, &thread_material(satin));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("thread material"), layout: &material_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            })
        });
        let real_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("realistic stitches"), bind_group_layouts: &[Some(&layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let realistic_pipeline = pipeline(
            &real_module,
            &real_layout,
            "real_vs",
            "real_fs",
            16,
            &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
        );
        let real_error = now(real_inner.pop());
        let realistic = match now(real_scope.pop()).or(real_error) {
            None => Some((realistic_pipeline, material)),
            Some(e) => {
                eprintln!("Realistic thread isn't available: {e}");
                None
            }
        };
        if let Some(e) = now(scope.pop()) {
            return Err(format!("shader: {e}"));
        }
        let align = device.limits().min_uniform_buffer_offset_alignment as u64;
        Ok(StitchRenderer {
            segs,
            realistic,
            pts,
            layout,
            stride: SLOT.div_ceil(align) * align,
            uniforms: Vec::new(),
            next: 0,
            scratch: Vec::new(),
            store: Store::new(),
            timer: bench::timing().then_some(Timer {
                target: None,
                format: target_format,
            }),
        })
    }

    /// Whether the Realistic look was built (else Simple draws).
    pub fn has_realistic(&self) -> bool {
        self.realistic.is_some()
    }

    /// A uniform buffer of at least `slots` slots for this callback: its
    /// index in `uniforms`.
    fn take_uniforms(&mut self, device: &wgpu::Device, slots: u64) -> usize {
        let i = self.next;
        self.next += 1;
        if self.uniforms.get(i).is_none_or(|u| u.slots < slots) {
            let slots = slots.next_power_of_two().max(16);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stitch uniforms"),
                size: slots * self.stride,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("stitch uniforms"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buf,
                        offset: 0,
                        size: NonZeroU64::new(SLOT),
                    }),
                }],
            });
            let u = Uniforms { buf, group, slots };
            if i < self.uniforms.len() {
                self.uniforms[i] = u;
            } else {
                self.uniforms.push(u);
            }
        }
        i
    }
}

impl StitchRenderer {
    /// The bench's timed copy of the frame's draws (see [`Timer`]).
    fn timed_pass(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, i: usize, d: &FrameDraw) {
        let Some(mut timer) = self.timer.take() else {
            return;
        };
        let size = [
            ((d.size[0] * d.ppp).round() as u32).max(1),
            ((d.size[1] * d.ppp).round() as u32).max(1),
        ];
        if timer.target.as_ref().is_none_or(|(_, s)| *s != size) {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("stitch timer"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: timer.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            timer.target = Some((tex.create_view(&Default::default()), size));
        }
        if let Some((view, _)) = &timer.target {
            // The uniforms written, and the GPU idle.
            queue.submit([]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let at = std::time::Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stitch timer"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.draw_into(&mut pass, i, d);
            drop(pass);
            queue.submit([encoder.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            bench::gpu_time(at.elapsed());
        }
        self.timer = Some(timer);
    }

    /// The frame's draws, into `pass`, with uniform buffer `i`: the
    /// segments drawn.
    fn draw_into(&self, pass: &mut wgpu::RenderPass<'_>, i: usize, d: &FrameDraw) -> u32 {
        let u = &self.uniforms[i];
        let n = d.cmds.len();
        let mut drawn = 0;
        // (`d.realistic` only where there's a Realistic pipeline: see
        // `StitchGpu::realistic`.)
        let real = self.realistic.as_ref().filter(|_| d.realistic);
        pass.set_pipeline(real.map_or(&self.segs, |r| &r.0));
        if let Some((_, material)) = real {
            pass.set_bind_group(1, &material[0], &[]);
        }
        let mut satin = false;
        for _ in 0..bench::repeat() {
            for (k, c) in d.cmds.iter().enumerate() {
                let Some(b) = self.store.blocks.get(&c.key) else {
                    continue;
                };
                let m = c.segs.min(b.n_segs);
                let Some(buf) = b.bufs.segs.as_ref().filter(|_| m > 0) else {
                    continue;
                };
                pass.set_bind_group(0, &u.group, &[(k as u64 * self.stride) as u32]);
                pass.set_vertex_buffer(0, buf.slice(..));
                for (range, material) in c.material_ranges(m) {
                    if let Some((_, groups)) = real
                        && satin != material
                    {
                        satin = material;
                        pass.set_bind_group(1, &groups[satin as usize], &[]);
                    }
                    pass.draw(0..4, range);
                }
                drawn += m;
            }
        }
        if d.point_r.is_some() {
            pass.set_pipeline(&self.pts);
            for (k, c) in d.cmds.iter().enumerate() {
                let Some(b) = self.store.blocks.get(&c.key) else {
                    continue;
                };
                let m = c.pts.min(b.n_pts);
                let Some(buf) = b.bufs.pts.as_ref().filter(|_| m > 0) else {
                    continue;
                };
                pass.set_bind_group(0, &u.group, &[((n + k) as u64 * self.stride) as u32]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..4, 0..m);
            }
        }
        drawn
    }
}

/// GPU time of the stitches, for the bench (`ZIGZAG_GPU_TIME=1`): each
/// frame's draws again, into a texture of the canvas's size, in a pass of
/// their own, submitted alone with the GPU idle and waited for. The same
/// as the OpenGL renderer's, so the two compare (Apple's GPUs time only
/// whole passes, and OpenGL's timer queries miss a tiled pass's work).
struct Timer {
    target: Option<(wgpu::TextureView, [u32; 2])>,
    format: wgpu::TextureFormat,
}


impl StitchRenderer {
    /// Before a frame's drawing (outside the render pass): make the
    /// buffers of blocks waiting, free those long unused, and write `d`'s
    /// uniforms. The uniform buffer to [`paint`](Self::paint) with, if
    /// there's anything to draw. Call [`end_frame`](Self::end_frame) once
    /// every draw of the frame is prepared.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: u64, d: &FrameDraw) -> Option<usize> {
        let buffer = |data: &[f32]| {
            (!data.is_empty()).then(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("stitches"),
                    contents: bytes(data),
                    usage: wgpu::BufferUsages::VERTEX,
                })
            })
        };
        self.store.sync(
            frame,
            |segs, pts| {
                Some(WgBufs {
                    segs: buffer(segs),
                    pts: buffer(pts),
                })
            },
            drop,
        );
        if !d.size[0].is_finite()
            || !d.size[1].is_finite()
            || d.size[0] <= 0.0
            || d.size[1] <= 0.0
        {
            return None;
        }
        // A slot per block for the segments, and per block for the
        // needle points when they show.
        let n = d.cmds.len() as u64;
        let slots = n * if d.point_r.is_some() { 2 } else { 1 };
        if slots > 0 {
            let i = self.take_uniforms(device, slots);
            let (px, aa) = d.px_aa();
            let thread_aa = d.lighting_or_aa(aa);
            let floats = (self.stride / 4) as usize;
            let len = slots as usize * floats;
            self.scratch.clear();
            self.scratch.resize(len, 0.0);
            let data = &mut self.scratch;
            let mut put = |k: usize, c: &Cmd, hw: f32, aa: f32| {
                let o = k * floats;
                data[o..o + 4].copy_from_slice(&c.lin);
                data[o + 4..o + 8].copy_from_slice(&c.color);
                data[o + 8..o + 10].copy_from_slice(&c.origin);
                data[o + 10..o + 12].copy_from_slice(&d.size);
                data[o + 12] = hw;
                data[o + 13] = aa;
                data[o + 14] = px;
                data[o + 15] = d.detail_or_shade();
                data[o + 16..o + 20].copy_from_slice(&d.fade);
            };
            for (k, c) in d.cmds.iter().enumerate() {
                put(k, c, d.half, thread_aa);
                if let Some(r) = d.point_r {
                    put(n as usize + k, c, r, (px / r).clamp(0.05, 1.0));
                }
            }
            queue.write_buffer(&self.uniforms[i].buf, 0, bytes(&self.scratch));
            self.timed_pass(device, queue, i, d);
            return Some(i);
        }
        None
    }

    /// The frame's draws are all prepared: the next frame's take the
    /// uniform buffers from the first again.
    pub fn end_frame(&mut self) {
        self.next = 0;
    }

    /// Draw `d` into `pass` with the uniforms [`prepare`](Self::prepare)
    /// wrote: the segments drawn.
    pub fn paint(&self, pass: &mut wgpu::RenderPass<'_>, uniforms: usize, d: &FrameDraw) -> u32 {
        self.draw_into(pass, uniforms, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_guards_zero_length_and_premultiplies_in_linear_space() {
        assert!(!SHADER.contains("/ i.len"));
        assert!(SHADER.contains("let safe_len = max(i.len, 1e-3);"));
        assert!(SHADER.contains("rgb = linear(rgb);"));
        assert!(SHADER.contains("return vec4<f32>(rgb * a, a);"));
        assert!(SHADER.contains("d / max(len, 1e-5)"));
        assert!(REAL_SHADER.contains("select(0.0,1.0,i.len>=1e-5)"));
        assert!(!SHADER.contains("real_fs"), "Simple builds without the Realistic look");
    }
}
