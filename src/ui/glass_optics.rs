//! Samples the already painted window, before the glass tint and foreground text.
use eframe::{
    egui_glow,
    glow::{self, HasContext},
};
use egui::{Color32, Context, CornerRadius, PaintCallbackInfo, Pos2, Rect, Shape};
use parking_lot::Mutex;
use std::sync::Arc;

type Shared = Arc<Mutex<Option<Optics>>>;

fn key() -> egui::Id {
    egui::Id::new("glass_optics")
}

pub(super) fn initialize(ctx: &Context, gl: Option<&glow::Context>) {
    let Some(gl) = gl else { return };
    match unsafe { Optics::new(gl) } {
        Ok(optics) => {
            ctx.data_mut(|data| data.insert_temp(key(), Arc::new(Mutex::new(Some(optics)))))
        }
        Err(error) => tracing::warn!(%error, "Glass optics unavailable"),
    }
}

pub(super) fn shutdown(ctx: &Context, gl: &glow::Context) {
    if let Some(shared) = shared(ctx) {
        if let Some(optics) = shared.lock().take() {
            unsafe {
                gl.delete_texture(optics.texture);
                gl.delete_vertex_array(optics.vao);
                gl.delete_program(optics.program);
            }
        }
    }
}

pub(super) fn available(ctx: &Context) -> bool {
    shared(ctx).is_some()
}

fn shared(ctx: &Context) -> Option<Shared> {
    ctx.data(|data| data.get_temp(key()))
}

pub(super) struct Material {
    pub radius: CornerRadius,
    pub blur: f32,
    pub thickness: f32,
    pub refraction: f32,
    pub dispersion: f32,
    pub tint: Color32,
    pub highlight: f32,
    pub pointer: Pos2,
    pub hover: f32,
    pub opacity: f32,
}

pub(super) fn shape(ctx: &Context, rect: Rect, material: Material) -> Option<Shape> {
    let shared = shared(ctx)?;
    Some(Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            if let Some(optics) = shared.lock().as_mut() {
                unsafe { optics.draw(painter.gl(), info, &material) }
            }
        })),
    }))
}

struct Optics {
    program: glow::Program,
    vao: glow::VertexArray,
    texture: glow::Texture,
    size: [i32; 2],
    viewport: Option<glow::UniformLocation>,
    crop: Option<glow::UniformLocation>,
    extent: Option<glow::UniformLocation>,
    lens: Option<glow::UniformLocation>,
    corners: Option<glow::UniformLocation>,
    tint: Option<glow::UniformLocation>,
    interaction: Option<glow::UniformLocation>,
    finish: Option<glow::UniformLocation>,
}

impl Optics {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let prefix = if gl.version().is_embedded {
            "#version 300 es\nprecision highp float;\n"
        } else {
            "#version 130\n"
        };
        let program = gl.create_program()?;
        for (stage, source) in [
            (glow::VERTEX_SHADER, VERTEX),
            (glow::FRAGMENT_SHADER, FRAGMENT),
        ] {
            let shader = match gl.create_shader(stage) {
                Ok(shader) => shader,
                Err(error) => {
                    gl.delete_program(program);
                    return Err(error);
                }
            };
            gl.shader_source(shader, &format!("{prefix}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let error = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(program);
                return Err(error);
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let error = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(error);
        }
        let vao = match gl.create_vertex_array() {
            Ok(vao) => vao,
            Err(error) => {
                gl.delete_program(program);
                return Err(error);
            }
        };
        let texture = match gl.create_texture() {
            Ok(texture) => texture,
            Err(error) => {
                gl.delete_vertex_array(vao);
                gl.delete_program(program);
                return Err(error);
            }
        };
        let uniform = |name| gl.get_uniform_location(program, name);
        Ok(Self {
            program,
            vao,
            texture,
            size: [0, 0],
            viewport: uniform("viewport"),
            crop: uniform("crop"),
            extent: uniform("extent"),
            lens: uniform("lens"),
            corners: uniform("corners"),
            tint: uniform("tint"),
            interaction: uniform("interaction"),
            finish: uniform("finish"),
        })
    }

    unsafe fn draw(&mut self, gl: &glow::Context, info: PaintCallbackInfo, m: &Material) {
        let v = info.viewport_in_pixels();
        let p = info.pixels_per_point;
        let clip = info.clip_rect.intersect(info.viewport);
        if !clip.is_positive() || v.width_px < 2 || v.height_px < 2 {
            return;
        }
        let padding = ((m.blur + m.refraction + m.dispersion + 2.0) * p).ceil();
        let [sw, sh] = info.screen_size_px.map(|n| n as f32);
        let x = (clip.left() * p - padding).floor().clamp(0.0, sw) as i32;
        let y = (sh - clip.bottom() * p - padding).floor().clamp(0.0, sh) as i32;
        let w = (clip.right() * p + padding).ceil().clamp(0.0, sw) as i32 - x;
        let h = (sh - clip.top() * p + padding).ceil().clamp(0.0, sh) as i32 - y;
        if w < 1 || h < 1 {
            return;
        }
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
        if w > self.size[0] || h > self.size[1] {
            self.size = [w.max(self.size[0]), h.max(self.size[1])];
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                self.size[0],
                self.size[1],
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
            }
        }
        gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, x, y, w, h);
        gl.use_program(Some(self.program));
        gl.bind_vertex_array(Some(self.vao));
        gl.uniform_4_f32(
            self.viewport.as_ref(),
            (info.viewport.left() * p).round(),
            sh - (info.viewport.bottom() * p).round(),
            (info.viewport.right() * p).round() - (info.viewport.left() * p).round(),
            (info.viewport.bottom() * p).round() - (info.viewport.top() * p).round(),
        );
        gl.uniform_4_f32(self.crop.as_ref(), x as f32, y as f32, w as f32, h as f32);
        gl.uniform_2_f32(
            self.extent.as_ref(),
            self.size[0] as f32,
            self.size[1] as f32,
        );
        gl.uniform_3_f32(
            self.lens.as_ref(),
            m.blur * p,
            m.thickness * p,
            m.refraction * p,
        );
        gl.uniform_4_f32(
            self.corners.as_ref(),
            f32::from(m.radius.nw) * p,
            f32::from(m.radius.ne) * p,
            f32::from(m.radius.sw) * p,
            f32::from(m.radius.se) * p,
        );
        let [r, g, b, a] = m.tint.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0);
        gl.uniform_4_f32(self.tint.as_ref(), r, g, b, a);
        gl.uniform_4_f32(
            self.interaction.as_ref(),
            m.pointer.x * p,
            sh - m.pointer.y * p,
            m.hover,
            m.dispersion * p,
        );
        gl.uniform_2_f32(self.finish.as_ref(), m.highlight, m.opacity);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        // egui_glow restores the program, VAO, blending and viewport after the callback.
    }
}

const VERTEX: &str = r#"
void main() {
    vec2 point = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(point * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAGMENT: &str = r#"
uniform sampler2D backdrop;
uniform vec4 viewport;
uniform vec4 crop;
uniform vec2 extent;
uniform vec3 lens;       // blur, edge thickness, refraction
uniform vec4 corners;
uniform vec4 tint;
uniform vec4 interaction; // pointer x/y, hover, dispersion
uniform vec2 finish;      // highlight, opacity
out vec4 fragment;

float round_box(vec2 at, vec2 half_size, float radius) {
    vec2 q = abs(at) - (half_size - radius);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

vec3 tap(vec2 at) {
    vec2 pixel = clamp(at - crop.xy, vec2(0.5), crop.zw - vec2(0.5));
    return texture(backdrop, pixel / extent).rgb;
}

void main() {
    vec2 pixel = gl_FragCoord.xy;
    vec2 half_size = viewport.zw * 0.5;
    vec2 local = pixel - (viewport.xy + half_size);
    float north = local.x < 0.0 ? corners.x : corners.y;
    float south = local.x < 0.0 ? corners.z : corners.w;
    float radius = min(local.y > 0.0 ? north : south, min(half_size.x, half_size.y));
    float dist = round_box(local, half_size, radius);
    float coverage = 1.0 - smoothstep(-1.0, 0.0, dist);
    if (coverage <= 0.0) discard;

    vec2 gradient = vec2(
        round_box(local + vec2(0.5, 0.0), half_size, radius) - round_box(local - vec2(0.5, 0.0), half_size, radius),
        round_box(local + vec2(0.0, 0.5), half_size, radius) - round_box(local - vec2(0.0, 0.5), half_size, radius)
    );
    vec2 normal = gradient / max(length(gradient), 0.001);
    float edge = 1.0 - smoothstep(0.0, lens.y, -dist);
    vec2 refracted = pixel - normal * lens.z * edge * edge;
    float blur = lens.x * mix(1.0, 0.45, edge);
    vec2 a = vec2(0.40, 0.92) * blur;
    vec2 b = vec2(-a.y, a.x);
    vec3 glass = tap(refracted) * 0.28;
    glass += (tap(refracted + a) + tap(refracted - a) + tap(refracted + b) + tap(refracted - b)) * 0.12;
    glass += (tap(refracted + vec2(blur * 0.5, 0.0)) + tap(refracted - vec2(blur * 0.5, 0.0))) * 0.12;
    if (interaction.w > 0.0) {
        vec2 fringe = normal * interaction.w * edge * edge;
        glass.rb = mix(glass.rb, vec2(tap(refracted - fringe).r, tap(refracted + fringe).b), edge * 0.72);
    }

    vec3 color = mix(glass, tint.rgb, tint.a * mix(1.0, 0.45, edge));
    float shine = exp(-pow(length((pixel - interaction.xy) / max(half_size, vec2(60.0))) * 1.4, 2.0));
    float rim = (1.0 - smoothstep(0.8, 2.6, -dist)) * (0.22 + max(normal.y, 0.0) * 0.25);
    color = mix(color, vec3(1.0), finish.x * (rim + interaction.z * shine * (0.04 + edge * 0.36)));
    float alpha = coverage * finish.y;
    fragment = vec4(color * alpha, alpha);
}
"#;
