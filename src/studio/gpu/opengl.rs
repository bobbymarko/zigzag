//! The stitch renderer on OpenGL (glow, GLSL): see [`super`].

use super::{FrameDraw, Store, bytes};
use eframe::egui::{self, Rect};
use eframe::glow::{self, HasContext};
use std::sync::{Arc, Mutex};

pub(super) struct GlState {
    gl: Arc<glow::Context>,
    vao: glow::VertexArray,
    /// The four corners of a quad, (end, side): the one per-vertex
    /// attribute, which every instance shares. (Deriving the corner from
    /// `gl_VertexID` with only instanced attributes enabled isn't
    /// reliable on every driver, Apple's among them.)
    corners: glow::Buffer,
    segs: Program,
    /// The Realistic look's program and its two yarn materials (general,
    /// satin). None where they wouldn't build: Simple draws instead.
    realistic: Option<(Program, [glow::Texture; 2])>,
    pts: Program,
    pub(super) store: Store<GlBufs>,
    /// The bench's GPU timer (see [`GlState::timed_copy`]).
    timer: Option<GlTimer>,
}

struct GlTimer {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    size: [i32; 2],
}

pub(super) struct GlBufs {
    segs: glow::Buffer,
    pts: glow::Buffer,
}

struct Program {
    id: glow::Program,
    /// `a_corner` (per vertex), `a_a`, and `a_b` for the segment shader
    /// (per instance).
    attr_corner: u32,
    attr: u32,
    attr_b: u32,
    u_lin: Option<glow::UniformLocation>,
    u_origin: Option<glow::UniformLocation>,
    u_size: Option<glow::UniformLocation>,
    u_half: Option<glow::UniformLocation>,
    u_aa: Option<glow::UniformLocation>,
    u_px: Option<glow::UniformLocation>,
    u_shade: Option<glow::UniformLocation>,
    u_color: Option<glow::UniformLocation>,
    u_fade: Option<glow::UniformLocation>,
    u_material: Option<glow::UniformLocation>,
}

const SEG_VERT: &str = r#"
uniform mat2 u_lin;
uniform vec2 u_origin;
uniform vec2 u_size;
uniform float u_half;
uniform float u_px;
uniform float u_shade;
in vec2 a_corner;
in vec2 a_a;
in vec2 a_b;
out float v_t;
out float v_s;
flat out float v_len;
void main() {
    // The quad's corner: which end of the segment (0 or 1), which side (±1).
    float end = a_corner.x;
    float side = a_corner.y;
    vec2 sa = u_lin * a_a + u_origin;
    vec2 sb = u_lin * a_b + u_origin;
    vec2 d = sb - sa;
    float len = length(d);
    vec2 dir = len > 1e-5 ? d / len : vec2(1.0, 0.0);
    vec2 n = vec2(-dir.y, dir.x);
    // Each stitch a little shorter than its span, so the needle points
    // show between them (thread only); half a pixel past that for the
    // feathered ends.
    float inset = u_shade * min((u_half - 0.5 * u_px) * 0.6, len * 0.2);
    float along = end * 2.0 - 1.0;
    vec2 p = mix(sa, sb, end) + dir * (along * (0.5 * u_px - inset)) + n * (u_half * side);
    gl_Position = vec4(p.x / u_size.x * 2.0 - 1.0, 1.0 - p.y / u_size.y * 2.0, 0.0, 1.0);
    v_t = side;
    v_len = len - 2.0 * inset;
    v_s = end * (v_len + u_px) - 0.5 * u_px;
}
"#;

const SEG_FRAG: &str = r#"
uniform vec4 u_color;
uniform vec4 u_fade;
uniform float u_aa;
uniform float u_px;
uniform float u_half;
uniform float u_shade;
in float v_t;
in float v_s;
flat in float v_len;
out vec4 f_color;
void main() {
    float t = abs(v_t);
    float a = (1.0 - smoothstep(1.0 - u_aa, 1.0, t)) * u_color.a;
    // Feathered ends, one pixel wide, centered on the stitch's end.
    a *= smoothstep(-0.5 * u_px, 0.5 * u_px, v_s) * smoothstep(-0.5 * u_px, 0.5 * u_px, v_len - v_s);
    vec3 c = u_color.rgb;
    // The painter's thread: a darker line at full width, the color at
    // 72% of it, and a lighter line 22% wide (at least 0.8 pt) along its
    // middle, over the middle 70% of the stitch.
    // (Not toward the light: rows of a fill overlap, and which of two
    // covers the other's edge comes of the order they were sewn in. Were the
    // two edges unlike, rows sewn upward would look unlike rows sewn
    // downward, and a fill sewn in halves would show where they meet.)
    float edge = smoothstep(0.72 - u_aa, 0.72 + u_aa, t);
    c = mix(c, c * 0.5, edge * u_shade);
    float hw = max(0.22, 0.4 / u_half);
    float hi = 1.0 - smoothstep(hw - u_aa, hw + u_aa, t);
    float safe_len = max(v_len, 1e-3);
    float along = v_s / safe_len;
    hi *= smoothstep(0.15 - u_px / safe_len, 0.15, along) * (1.0 - smoothstep(0.85, 0.85 + u_px / safe_len, along));
    c = mix(c, mix(u_color.rgb, vec3(1.0), 0.45), hi * u_shade * (1.0 - edge));
    // Stitches still to sew: faded toward the fabric's color.
    c = mix(c, u_fade.rgb, u_fade.a);
    f_color = vec4(c * a, a);
}
"#;

const REAL_VERT: &str = r#"
uniform mat2 u_lin;
uniform vec2 u_origin;
uniform vec2 u_size;
uniform float u_half;
uniform float u_px;
in vec2 a_corner;
in vec2 a_a;
in vec2 a_b;
out float v_t;
out float v_s;
flat out float v_len;
flat out float v_seed;
flat out float v_light;
flat out float v_row;
void main() {
    // The quad's corner: which end of the segment (0 or 1), which side (±1).
    float end = a_corner.x;
    float side = a_corner.y;
    vec2 sa = u_lin * a_a + u_origin;
    vec2 sb = u_lin * a_b + u_origin;
    bool reverse = a_a.x > a_b.x || (a_a.x == a_b.x && a_a.y > a_b.y);
    if (reverse) {
        vec2 tmp = sa;
        sa = sb;
        sb = tmp;
    }
    vec2 d = sb - sa;
    float len = length(d);
    vec2 dir = len > 1e-5 ? d / len : vec2(1.0, 0.0);
    vec2 n = vec2(-dir.y, dir.x);
    float pad = u_half;
    float along = mix(-0.5*u_px,len+0.5*u_px,end);
    vec2 p = sa + dir * along + n * (pad * side);
    gl_Position = vec4(p.x / u_size.x * 2.0 - 1.0, 1.0 - p.y / u_size.y * 2.0, 0.0, 1.0);
    v_t = pad * side / max(u_half - 0.5 * u_px, 1e-4);
    v_len = len / u_px;
    v_s = along / u_px;
    // Stable in document space, not screen space: no crawling when panning.
    v_seed = fract(dot(min(a_a, a_b), vec2(0.071, 0.113)));
    v_light = dot(n, vec2(-0.32, -0.48));
    v_row = reverse ? 0.93 : 1.0;
}
"#;

const REAL_FRAG: &str = r#"
uniform vec4 u_color;
uniform vec4 u_fade;
uniform float u_px;
uniform float u_half;
uniform float u_shade;
uniform float u_aa;
uniform sampler2D u_material;
in float v_t;
in float v_s;
flat in float v_len;
flat in float v_seed;
flat in float v_light;
flat in float v_row;
out vec4 f_color;
void main() {
    if (v_len < 1e-5) {
        f_color = vec4(0.0);
        return;
    }
    float radius = max(u_half / u_px - 0.5, 1e-4);
    float x = clamp(v_t, -1.0, 1.0);
    float crown = 1.0 - x*x;
    float detail = u_shade;
    float end_dist = min(v_s, v_len-v_s);
    float lod = u_aa;
    // Keep the footprint and width fixed. Rounded tips are inside the
    // segment span, so no extra shadow or capsule overdraw is needed.
    // Analytic pixel coverage, including subpixel strands.
    // Half a pixel past the end: two stitches meeting at a needle point
    // each cover the pixel there whole, not half (two halves blended one
    // over the other leave a quarter, a faint line across a row).
    float cap = clamp(min(v_len, end_dist + 1.0), 0.0, 1.0);
    float alpha = clamp(min(2.0*radius,(1.0-abs(v_t))*radius+0.5),0.0,1.0);
    float relief = 1.0;
    float end_light = mix(1.0, 2.0*v_row-1.0, lod);
    if (detail > 0.0) {
        vec4 yarn = texture(u_material, vec2(v_s/(9.0*radius) + 0.15*v_seed, x*0.5+0.5));
        relief = mix(1.0, 0.80+0.28*clamp((yarn.r-0.70)/0.28,0.0,1.0), detail);
        // The tip narrows to the middle 60% of the thread, not to a
        // point: where two stitches of a row meet at a needle point, a
        // pointed end would leave a slit of fabric across the row that the
        // rows beside it don't cover (in a fill they overlap only its edges).
        float tip = 0.8*clamp(1.0-end_dist/max(min(radius*0.65,v_len*0.4),1e-4),0.0,1.0);
        float roundness = 1.0-smoothstep(0.88,1.0,x*x+tip*tip);
        alpha *= mix(1.0,yarn.g*roundness,detail);
        // The dip into the fabric is a few thread widths long, however
        // long the stitch: a long satin stitch stays bright between its ends.
        float body = smoothstep(0.0,max(min(radius*3.0,v_len*0.5),1e-4),end_dist);
        end_light = mix(end_light, (0.60+0.40*body)*v_row, detail);
    }
    // The light across the thread from the top left, on its middle only:
    // a row's edges can be under the rows beside it, which edge by the
    // order they were sewn in, so both edges are shaded alike (or a fill
    // sewn in halves shows a line where they meet).
    float side_light = 1.0-smoothstep(0.05,0.2,abs(x));
    float light = (mix(0.63,0.76,detail)+mix(0.43,0.30,detail)*crown+0.20*x*side_light*v_light)*relief;
    float sheen = crown*(0.24+0.18*detail)*relief*relief;
    vec3 dye = u_color.rgb;
    // A dark thread has little of its own color to brighten: a faint
    // neutral sheen keeps its stitches apart. A mid or light one is unchanged.
    float dark = 1.0-dot(dye,vec3(0.299,0.587,0.114));
    vec3 luster = min(dye*1.45+vec3(0.035+0.16*dark*dark*dark*dark),vec3(1.0));
    vec3 c = mix(dye,mix(dye*light,luster,sheen)*end_light,lod);
    float a = alpha*cap*u_color.a;
    // Stitches still to sew: faded toward the fabric's color.
    c = mix(c, u_fade.rgb, u_fade.a);
    f_color = vec4(c*a,a);
}
"#;

const PT_VERT: &str = r#"
uniform mat2 u_lin;
uniform vec2 u_origin;
uniform vec2 u_size;
uniform float u_half;
in vec2 a_corner;
in vec2 a_a;
out vec2 v_uv;
void main() {
    vec2 corner = vec2(a_corner.x * 2.0 - 1.0, a_corner.y);
    vec2 p = u_lin * a_a + u_origin + corner * u_half;
    gl_Position = vec4(p.x / u_size.x * 2.0 - 1.0, 1.0 - p.y / u_size.y * 2.0, 0.0, 1.0);
    v_uv = corner;
}
"#;

const PT_FRAG: &str = r#"
uniform vec4 u_color;
uniform vec4 u_fade;
uniform float u_aa;
in vec2 v_uv;
out vec4 f_color;
void main() {
    float d = length(v_uv);
    float a = (1.0 - smoothstep(1.0 - u_aa, 1.0, d)) * u_color.a;
    f_color = vec4(mix(u_color.rgb, u_fade.rgb, u_fade.a) * a, a);
}
"#;

unsafe fn compile(gl: &glow::Context, vert: &str, frag: &str) -> Result<Program, String> {
    let version = eframe::egui_glow::ShaderVersion::get(gl);
    if !version.is_new_shader_interface() {
        return Err(format!("needs GLSL 1.40 or ES 3.00, have {version:?}"));
    }
    // Instanced drawing (`glVertexAttribDivisor`): core in GL 3.3 and ES
    // 3.0, an extension before (a 3.1 or 3.2 driver has GLSL 1.40 without it).
    let v = gl.version();
    if !v.is_embedded
        && (v.major, v.minor) < (3, 3)
        && !gl.supported_extensions().contains("GL_ARB_instanced_arrays")
    {
        return Err(format!("needs OpenGL 3.3, have {}.{}", v.major, v.minor));
    }
    let prelude = match version {
        eframe::egui_glow::ShaderVersion::Es300 => "#version 300 es\nprecision highp float;\n",
        _ => "#version 140\n",
    };
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [(glow::VERTEX_SHADER, vert), (glow::FRAGMENT_SHADER, frag)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{prelude}{src}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                for prev in shaders {
                    gl.detach_shader(program, prev);
                    gl.delete_shader(prev);
                }
                gl.delete_program(program);
                return Err(format!("shader: {log}"));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.link_program(program);
        for s in shaders {
            gl.detach_shader(program, s);
            gl.delete_shader(s);
        }
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("link: {log}"));
        }
        let attr = gl
            .get_attrib_location(program, "a_a")
            .ok_or("no a_a attribute")?;
        let attr_b = gl.get_attrib_location(program, "a_b").unwrap_or(attr);
        let attr_corner = gl
            .get_attrib_location(program, "a_corner")
            .ok_or("no a_corner attribute")?;
        let u = |name: &str| gl.get_uniform_location(program, name);
        Ok(Program {
            id: program,
            attr_corner,
            attr,
            attr_b,
            u_lin: u("u_lin"),
            u_origin: u("u_origin"),
            u_size: u("u_size"),
            u_half: u("u_half"),
            u_aa: u("u_aa"),
            u_px: u("u_px"),
            u_shade: u("u_shade"),
            u_color: u("u_color"),
            u_fade: u("u_fade"),
            u_material: u("u_material"),
        })
    }
}

/// The frame's paint callback.
pub(super) fn callback(
    state: Arc<Mutex<GlState>>,
    rect: Rect,
    draw: FrameDraw,
    frame: u64,
) -> egui::Shape {
    let callback = eframe::egui_glow::CallbackFn::new(move |_info, _painter| {
        if let Ok(mut s) = state.lock() {
            unsafe { s.paint(&draw, frame) };
        }
    });
    egui::Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(callback),
    })
}

/// The Realistic look's program and its yarn materials (general, satin),
/// each a texture with its mip levels. On failure nothing is left behind.
unsafe fn realistic_program(gl: &glow::Context) -> Result<(Program, [glow::Texture; 2]), String> {
    unsafe {
        // (Only this setup's errors are to be read below.)
        for _ in 0..16 {
            if gl.get_error() == glow::NO_ERROR {
                break;
            }
        }
        let program = compile(gl, REAL_VERT, REAL_FRAG)?;
        let mut textures = Vec::new();
        for satin in [false, true] {
            let texture = match gl.create_texture() {
                Ok(t) => t,
                Err(e) => {
                    for t in textures {
                        gl.delete_texture(t);
                    }
                    gl.delete_program(program.id);
                    return Err(e);
                }
            };
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            let data = super::thread_material(satin);
            let [mut w, mut h] = super::MATERIAL_SIZE;
            let mut start = 0;
            // Tightly packed RG8 mip levels (including 1x1 = 2 bytes) need alignment 1.
            let was_unpack = gl.get_parameter_i32(glow::UNPACK_ALIGNMENT);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            for level in 0..super::MATERIAL_LEVELS {
                let end = start + (w * h * 2) as usize;
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    level as i32,
                    glow::RG8 as i32,
                    w as i32,
                    h as i32,
                    0,
                    glow::RG,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&data[start..end])),
                );
                start = end;
                w = (w / 2).max(1);
                h = (h / 2).max(1);
            }
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, was_unpack);
            for (name, value) in [
                (glow::TEXTURE_WRAP_S, glow::REPEAT),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            textures.push(texture);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        let error = gl.get_error();
        if error != glow::NO_ERROR {
            for t in &textures {
                gl.delete_texture(*t);
            }
            gl.delete_program(program.id);
            return Err(format!("GL error {error:#x} making the yarn material"));
        }
        Ok((program, [textures[0], textures[1]]))
    }
}

impl GlState {
    pub(super) fn new(gl: Arc<glow::Context>) -> Result<Self, String> {
        unsafe {
            let vao = gl.create_vertex_array()?;
            let corners = match gl.create_buffer() {
                Ok(b) => b,
                Err(e) => {
                    gl.delete_vertex_array(vao);
                    return Err(e);
                }
            };
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(corners));
            let quad: [f32; 8] = [0.0, -1.0, 0.0, 1.0, 1.0, -1.0, 1.0, 1.0];
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&quad), glow::STATIC_DRAW);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            let segs = match compile(&gl, SEG_VERT, SEG_FRAG) {
                Ok(p) => p,
                Err(e) => {
                    gl.delete_buffer(corners);
                    gl.delete_vertex_array(vao);
                    return Err(e);
                }
            };
            let pts = match compile(&gl, PT_VERT, PT_FRAG) {
                Ok(p) => p,
                Err(e) => {
                    gl.delete_program(segs.id);
                    gl.delete_buffer(corners);
                    gl.delete_vertex_array(vao);
                    return Err(e);
                }
            };
            // (Optional: a driver that rejects it still draws Simple.)
            let realistic = match realistic_program(&gl) {
                Ok(r) => Some(r),
                Err(e) => {
                    eprintln!("Realistic thread isn't available: {e}");
                    None
                }
            };
            Ok(GlState {
                gl,
                vao,
                corners,
                segs,
                realistic,
                pts,
                store: Store::new(),
                timer: None,
            })
        }
    }

    /// Whether the Realistic look was built (else Simple draws).
    pub(super) fn has_realistic(&self) -> bool {
        self.realistic.is_some()
    }

    /// Free everything on the GL context (app exit).
    pub(super) fn destroy(&mut self) {
        unsafe {
            for (_, b) in self.store.blocks.drain() {
                self.gl.delete_buffer(b.bufs.segs);
                self.gl.delete_buffer(b.bufs.pts);
            }
            if let Some(t) = self.timer.take() {
                self.gl.delete_framebuffer(t.fbo);
                self.gl.delete_texture(t.tex);
            }
            self.gl.delete_program(self.segs.id);
            if let Some((p, textures)) = self.realistic.take() {
                self.gl.delete_program(p.id);
                for texture in textures {
                    self.gl.delete_texture(texture);
                }
            }
            self.gl.delete_program(self.pts.id);
            self.gl.delete_buffer(self.corners);
            self.gl.delete_vertex_array(self.vao);
        }
    }

    /// This frame's draws, into the framebuffer bound: the segments drawn.
    unsafe fn draw_cmds(&self, draw: &FrameDraw) -> u32 {
        let gl = &self.gl;
        unsafe {
            let (px, aa) = draw.px_aa();
            let repeat = super::bench::repeat();
            let mut drawn = 0;
            // (`draw.realistic` only where there's a Realistic program:
            // see `StitchGpu::realistic`.)
            let real = self.realistic.as_ref().filter(|_| draw.realistic);
            let p = real.map_or(&self.segs, |r| &r.0);
            gl.use_program(Some(p.id));
            if let Some((_, material)) = real {
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(material[0]));
                gl.uniform_1_i32(p.u_material.as_ref(), 0);
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
            gl.enable_vertex_attrib_array(p.attr_corner);
            gl.vertex_attrib_divisor(p.attr_corner, 0);
            gl.vertex_attrib_pointer_f32(p.attr_corner, 2, glow::FLOAT, false, 8, 0);
            gl.uniform_2_f32(p.u_size.as_ref(), draw.size[0], draw.size[1]);
            gl.uniform_1_f32(p.u_half.as_ref(), draw.half);
            gl.uniform_1_f32(p.u_aa.as_ref(), draw.lighting_or_aa(aa));
            gl.uniform_1_f32(p.u_px.as_ref(), px);
            gl.uniform_1_f32(p.u_shade.as_ref(), draw.detail_or_shade());
            gl.uniform_4_f32_slice(p.u_fade.as_ref(), &draw.fade);
            gl.enable_vertex_attrib_array(p.attr);
            gl.enable_vertex_attrib_array(p.attr_b);
            gl.vertex_attrib_divisor(p.attr, 1);
            gl.vertex_attrib_divisor(p.attr_b, 1);
            let mut satin = false;
            for _ in 0..repeat {
                for c in &draw.cmds {
                    let Some(b) = self.store.blocks.get(&c.key) else {
                        continue;
                    };
                    let n = c.segs.min(b.n_segs);
                    if n == 0 {
                        continue;
                    }
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(b.bufs.segs));
                    gl.uniform_matrix_2_f32_slice(p.u_lin.as_ref(), false, &c.lin);
                    gl.uniform_2_f32(p.u_origin.as_ref(), c.origin[0], c.origin[1]);
                    gl.uniform_4_f32(
                        p.u_color.as_ref(),
                        c.color[0],
                        c.color[1],
                        c.color[2],
                        c.color[3],
                    );
                    for (range, material) in c.material_ranges(n) {
                        if let Some((_, textures)) = real
                            && satin != material
                        {
                            satin = material;
                            gl.bind_texture(glow::TEXTURE_2D, Some(textures[satin as usize]));
                        }
                        let offset = range.start as i32 * 16;
                        gl.vertex_attrib_pointer_f32(p.attr, 2, glow::FLOAT, false, 16, offset);
                        gl.vertex_attrib_pointer_f32(p.attr_b, 2, glow::FLOAT, false, 16, offset + 8);
                        gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, range.len() as i32);
                    }
                    drawn += n;
                }
            }
            gl.vertex_attrib_divisor(p.attr, 0);
            gl.vertex_attrib_divisor(p.attr_b, 0);
            gl.disable_vertex_attrib_array(p.attr);
            gl.disable_vertex_attrib_array(p.attr_b);
            gl.disable_vertex_attrib_array(p.attr_corner);

            if real.is_some() {
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            if let Some(r) = draw.point_r {
                let p = &self.pts;
                gl.use_program(Some(p.id));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
                gl.enable_vertex_attrib_array(p.attr_corner);
                gl.vertex_attrib_divisor(p.attr_corner, 0);
                gl.vertex_attrib_pointer_f32(p.attr_corner, 2, glow::FLOAT, false, 8, 0);
                gl.uniform_2_f32(p.u_size.as_ref(), draw.size[0], draw.size[1]);
                gl.uniform_1_f32(p.u_half.as_ref(), r);
                gl.uniform_1_f32(p.u_aa.as_ref(), (px / r).clamp(0.05, 1.0));
                gl.uniform_4_f32_slice(p.u_fade.as_ref(), &draw.fade);
                gl.enable_vertex_attrib_array(p.attr);
                gl.vertex_attrib_divisor(p.attr, 1);
                for c in &draw.cmds {
                    let Some(b) = self.store.blocks.get(&c.key) else {
                        continue;
                    };
                    let n = c.pts.min(b.n_pts);
                    if n == 0 {
                        continue;
                    }
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(b.bufs.pts));
                    gl.vertex_attrib_pointer_f32(p.attr, 2, glow::FLOAT, false, 8, 0);
                    gl.uniform_matrix_2_f32_slice(p.u_lin.as_ref(), false, &c.lin);
                    gl.uniform_2_f32(p.u_origin.as_ref(), c.origin[0], c.origin[1]);
                    gl.uniform_4_f32(
                        p.u_color.as_ref(),
                        c.color[0],
                        c.color[1],
                        c.color[2],
                        c.color[3],
                    );
                    gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, n as i32);
                }
                gl.vertex_attrib_divisor(p.attr, 0);
                gl.disable_vertex_attrib_array(p.attr);
                gl.disable_vertex_attrib_array(p.attr_corner);
            }
            drawn
        }
    }

    /// The bench's timed copy of the frame's draws (`ZIGZAG_GPU_TIME=1`):
    /// into a texture of the canvas's size with the GPU idle, waited for
    /// (`glFinish`), as the wgpu renderer's is.
    unsafe fn timed_copy(&mut self, draw: &FrameDraw) {
        unsafe {
            let gl = self.gl.clone();
            let t = match &mut self.timer {
                Some(t) => t,
                None => {
                    let Ok(fbo) = gl.create_framebuffer() else {
                        return;
                    };
                    let Ok(tex) = gl.create_texture() else {
                        gl.delete_framebuffer(fbo);
                        return;
                    };
                    self.timer = Some(GlTimer {
                        fbo,
                        tex,
                        size: [0, 0],
                    });
                    self.timer.as_mut().unwrap()
                }
            };
            let size = [
                ((draw.size[0] * draw.ppp).round() as i32).max(1),
                ((draw.size[1] * draw.ppp).round() as i32).max(1),
            ];
            let was_fbo = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            if t.size != size {
                gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    size[0],
                    size[1],
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(t.tex),
                    0,
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, was_fbo);
                t.size = size;
            }
            let fbo = t.fbo;
            let mut viewport = [0i32; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            gl.finish();
            let at = std::time::Instant::now();
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.viewport(0, 0, size[0], size[1]);
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(1.0, 1.0, 1.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            self.draw_cmds(draw);
            gl.finish();
            super::bench::gpu_time(at.elapsed());
            gl.bind_framebuffer(glow::FRAMEBUFFER, was_fbo);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
        }
    }

    fn upload(gl: &glow::Context, data: &[f32]) -> Option<glow::Buffer> {
        unsafe {
            let buf = gl.create_buffer().ok()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buf));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(data), glow::STATIC_DRAW);
            Some(buf)
        }
    }

    /// On the GL thread, inside egui's paint: take in new blocks, free
    /// forgotten ones, draw this frame's.
    unsafe fn paint(&mut self, draw: &FrameDraw, frame: u64) {
        let at = std::time::Instant::now();
        unsafe {
            let gl = self.gl.clone();
            gl.bind_vertex_array(Some(self.vao));
            self.store.sync(
                frame,
                |segs, pts| {
                    let s = Self::upload(&gl, segs)?;
                    match Self::upload(&gl, pts) {
                        Some(p) => Some(GlBufs { segs: s, pts: p }),
                        None => {
                            gl.delete_buffer(s);
                            None
                        }
                    }
                },
                |b| {
                    gl.delete_buffer(b.segs);
                    gl.delete_buffer(b.pts);
                },
            );

            let drawn = self.draw_cmds(draw);
            if super::bench::timing() {
                self.timed_copy(draw);
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.bind_vertex_array(None);
            super::bench::painted(drawn, at.elapsed());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragment_shader_guards_zero_length_stitches() {
        assert!(!SEG_FRAG.contains("/ v_len"));
        assert!(SEG_FRAG.contains("float safe_len = max(v_len, 1e-3);"));
        assert!(REAL_FRAG.contains("if (v_len < 1e-5)"));
        assert!(REAL_VERT.contains("max(u_half - 0.5 * u_px, 1e-4)"));
    }
}
