//! Background lighting for the workspace canvas.
use eframe::{
    egui_glow::CallbackFn,
    glow::{self, HasContext},
};
use egui::{
    pos2, vec2, Color32, Mesh, PaintCallback, PaintCallbackInfo, Painter, Pos2, Rect, Shape,
};
use std::{f32::consts::TAU, sync::Arc, time::Duration};

use super::theme;

const WATER_PERIOD: f64 = 13.0;
const MOON_PERIOD: f64 = 14.0;
const STATIC_TIME: f64 = 1.2;

pub struct AmbientLight {
    program: Option<Arc<Program>>,
    cached_shape: Option<(Light, Shape)>,
    time: f64,
    last_tick: Option<f64>,
}

impl AmbientLight {
    pub fn new(gl: Option<&glow::Context>) -> Self {
        let program = gl.and_then(|gl| match unsafe { Program::new(gl) } {
            Ok(program) => Some(Arc::new(program)),
            Err(error) => {
                tracing::warn!(%error, "Ambient shader unavailable; using the mesh");
                None
            }
        });
        Self {
            program,
            cached_shape: None,
            time: STATIC_TIME,
            last_tick: None,
        }
    }

    pub fn suspend(&mut self) {
        self.last_tick = None;
    }

    pub fn paint(&mut self, painter: &Painter, canvas: Rect, corner: f32) {
        let canvas = canvas.shrink(1.0);
        if !canvas.is_positive() {
            self.suspend();
            return;
        }
        let ctx = painter.ctx();
        let (now, predicted_dt, focused) =
            ctx.input(|input| (input.time, input.predicted_dt, input.focused));
        let reduced = theme::reduced_motion(ctx);
        if focused && !reduced {
            if let Some(last) = self.last_tick.replace(now) {
                self.time += (now - last).clamp(0.0, 0.15);
            }
            // egui subtracts predicted_dt when it hands a repaint deadline to eframe.
            ctx.request_repaint_after(
                Duration::from_millis(33) + Duration::from_secs_f32(predicted_dt),
            );
        } else {
            self.suspend();
        }

        let dark = theme::is_dark();
        let period = if dark { MOON_PERIOD } else { WATER_PERIOD };
        let time = if reduced { STATIC_TIME } else { self.time };
        let phase = (time.rem_euclid(period) / period) as f32 * TAU;
        let center = canvas.min + canvas.size() * vec2(0.022, 0.027);
        let radius = canvas.size().min_elem() * if dark { 0.94 } else { 0.99 };
        let bounds = Rect::from_center_size(center, vec2(2.0, 2.0) * radius).intersect(canvas);
        if !bounds.is_positive() || !bounds.intersects(painter.clip_rect()) {
            return;
        }
        let light = Light {
            canvas,
            bounds,
            center,
            radius,
            corner: corner.min(canvas.size().min_elem() * 0.5),
            phase,
            dark,
        };
        if self
            .cached_shape
            .as_ref()
            .is_none_or(|(previous, _)| *previous != light)
        {
            let shape = if let Some(program) = self.program.clone() {
                Shape::Callback(PaintCallback {
                    rect: bounds,
                    callback: Arc::new(CallbackFn::new(move |info, painter| unsafe {
                        program.paint(painter.gl(), info, light);
                    })),
                })
            } else {
                light.fallback()
            };
            self.cached_shape = Some((light, shape));
        }
        if let Some((_, shape)) = &self.cached_shape {
            painter.add(shape.clone());
        }
    }

    pub fn shutdown(&mut self, gl: &glow::Context) {
        self.cached_shape = None;
        if let Some(program) = self.program.take() {
            unsafe {
                gl.delete_vertex_array(program.quad);
                gl.delete_program(program.id);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Light {
    canvas: Rect,
    bounds: Rect,
    center: Pos2,
    radius: f32,
    corner: f32,
    phase: f32,
    dark: bool,
}

struct Program {
    id: glow::Program,
    quad: glow::VertexArray,
    screen: Option<glow::UniformLocation>,
    canvas: Option<glow::UniformLocation>,
    light: Option<glow::UniformLocation>,
    animation: Option<glow::UniformLocation>,
}

impl Program {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let prefix = if gl.version().is_embedded {
            "#version 300 es\nprecision highp float;\n"
        } else {
            "#version 130\n"
        };
        let id = gl.create_program()?;
        for (stage, source) in [
            (glow::VERTEX_SHADER, VERTEX),
            (glow::FRAGMENT_SHADER, include_str!("ambient.frag")),
        ] {
            let shader = match gl.create_shader(stage) {
                Ok(shader) => shader,
                Err(error) => {
                    gl.delete_program(id);
                    return Err(error);
                }
            };
            gl.shader_source(shader, &format!("{prefix}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let error = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(id);
                return Err(error);
            }
            gl.attach_shader(id, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(id);
        if !gl.get_program_link_status(id) {
            let error = gl.get_program_info_log(id);
            gl.delete_program(id);
            return Err(error);
        }
        let quad = match gl.create_vertex_array() {
            Ok(quad) => quad,
            Err(error) => {
                gl.delete_program(id);
                return Err(error);
            }
        };
        let uniform = |name| gl.get_uniform_location(id, name);
        Ok(Self {
            id,
            quad,
            screen: uniform("screen_height"),
            canvas: uniform("canvas_pixels"),
            light: uniform("light_pixels"),
            animation: uniform("animation"),
        })
    }

    unsafe fn paint(&self, gl: &glow::Context, info: PaintCallbackInfo, light: Light) {
        let viewport = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let left = viewport.left_px.max(clip.left_px);
        let bottom = viewport.from_bottom_px.max(clip.from_bottom_px);
        let right = (viewport.left_px + viewport.width_px).min(clip.left_px + clip.width_px);
        let top = (viewport.from_bottom_px + viewport.height_px)
            .min(clip.from_bottom_px + clip.height_px);
        if left >= right || bottom >= top {
            return;
        }
        gl.scissor(left, bottom, right - left, top - bottom);
        gl.use_program(Some(self.id));
        gl.bind_vertex_array(Some(self.quad));
        let p = info.pixels_per_point;
        gl.uniform_1_f32(self.screen.as_ref(), info.screen_size_px[1] as f32);
        gl.uniform_4_f32(
            self.canvas.as_ref(),
            light.canvas.left() * p,
            light.canvas.top() * p,
            light.canvas.width() * p,
            light.canvas.height() * p,
        );
        gl.uniform_4_f32(
            self.light.as_ref(),
            light.center.x * p,
            light.center.y * p,
            light.radius * p,
            light.corner * p,
        );
        gl.uniform_2_f32(
            self.animation.as_ref(),
            light.phase,
            u8::from(light.dark) as f32,
        );
        // Glow already configured the viewport and premultiplied blending for this callback.
        gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
    }
}

const VERTEX: &str = r#"
void main() {
    vec2 corner = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
"#;

impl Light {
    fn fallback(self) -> Shape {
        // Sample the same broad lighting field into a single mesh. Each row
        // is fitted to the rounded canvas, so its triangles cannot cross the corner.
        let spacing = self.radius / 32.0;
        let nx = (self.bounds.width() / spacing).ceil().clamp(1.0, 76.0) as u32;
        let ny = (self.bounds.height() / spacing).ceil().clamp(1.0, 76.0) as u32;
        let stride = nx + 1;
        let mut mesh = Mesh::default();
        mesh.vertices.reserve((stride * (ny + 1)) as usize);
        mesh.indices.reserve((nx * ny * 6) as usize);
        for row in 0..=ny {
            let y = egui::lerp(self.bounds.y_range(), row as f32 / ny as f32);
            let dy = (self.canvas.top() + self.corner - y)
                .max(y - (self.canvas.bottom() - self.corner))
                .max(0.0);
            let inset = self.corner - (self.corner * self.corner - dy * dy).max(0.0).sqrt();
            let left = (self.canvas.left() + inset).max(self.bounds.left());
            let right = (self.canvas.right() - inset)
                .min(self.bounds.right())
                .max(left);
            for column in 0..=nx {
                let point = pos2(egui::lerp(left..=right, column as f32 / nx as f32), y);
                mesh.colored_vertex(point, self.sample(point));
                if row < ny && column < nx {
                    let a = row * stride + column;
                    mesh.add_triangle(a, a + 1, a + stride);
                    mesh.add_triangle(a + 1, a + stride + 1, a + stride);
                }
            }
        }
        Shape::mesh(mesh)
    }

    fn sample(self, point: Pos2) -> Color32 {
        let p = (point - self.center) / self.radius;
        let r = p.length();
        if r >= 1.0 {
            return Color32::TRANSPARENT;
        }
        let (sin, cos) = self.phase.sin_cos();
        let orbit = vec2(cos, sin);
        let envelope = 1.0 - smooth(0.0, 1.0, r);
        let drift = flow(p, orbit);
        let (color, alpha) = if self.dark {
            let silk = smooth(0.15, 0.83, drift);
            let peak = 0.0735 + 0.012 * orbit.y;
            let body = egui::lerp(1.0..=(0.68 + 0.32 * silk), smooth(0.0, 0.32, r));
            ([0.955, 0.975, 1.0], peak * envelope * body)
        } else {
            let angle = p.y.atan2(p.x.max(0.001)) + (drift - 0.5) * 0.12;
            let beam = |axis: f32, width: f32| 1.0 - smooth(0.0, width, (angle - axis).abs());
            let beams = 0.38 * (0.90 + 0.10 * orbit.y) * beam(0.30 + 0.06 * orbit.x, 0.27)
                + 0.43 * (0.91 - 0.09 * orbit.x) * beam(0.70 + 0.05 * orbit.y, 0.30)
                + 0.33 * (0.92 + 0.08 * orbit.x) * beam(1.12 - 0.06 * orbit.y, 0.29);
            let water = smooth(0.17, 0.82, drift);
            let peak = 0.123 + 0.012 * orbit.y;
            let body = (0.061 + 0.051 * water + 0.108 * beams).min(0.14);
            let alpha = egui::lerp(peak..=body, smooth(0.04, 0.24, r)) * envelope;
            let ice = [125_u8, 211, 252];
            let sky = [56_u8, 189, 248];
            let cyan = [34_u8, 211, 238];
            let tint = (0.11 + 0.42 * beams + 0.21 * (1.0 - water)).clamp(0.0, 1.0);
            let color = std::array::from_fn(|i| {
                let color = egui::lerp(f32::from(sky[i])..=f32::from(cyan[i]), water * 0.62);
                egui::lerp(color..=f32::from(ice[i]), tint) / 255.0
            });
            (color, alpha)
        };
        let byte = |component: f32| (component * 255.0).round() as u8;
        Color32::from_rgba_premultiplied(
            byte(color[0] * alpha),
            byte(color[1] * alpha),
            byte(color[2] * alpha),
            byte(alpha),
        )
    }
}

// Keep the fallback's broad field in sync with ambient.frag. Per-pixel dither is only
// applied in the shader, where it does not turn into interpolated mesh noise.
fn flow(p: egui::Vec2, orbit: egui::Vec2) -> f32 {
    let q = vec2(p.dot(vec2(1.15, 1.15)), p.dot(vec2(-1.75, 1.75)));
    let q = q + vec2(
        value_noise(q * 0.61 + orbit * 0.24 + vec2(3.2, 1.1)) - 0.5,
        value_noise(q * 0.66 - orbit * 0.24 + vec2(1.7, 6.3)) - 0.5,
    ) * 0.58;
    let bend = value_noise(q * 0.72 + orbit * 0.32 + vec2(8.2, 4.4)) - 0.5;
    let q = q + vec2(bend * 0.38, bend * -0.25);
    0.61 * value_noise(q + orbit * 0.27 + vec2(2.7, 4.1))
        + 0.28 * value_noise(q * 1.60 - orbit * 0.30 + vec2(8.5, 3.1))
        + 0.11 * value_noise(q * 2.32 + orbit * 0.35 + vec2(2.2, 11.3))
}

fn value_noise(p: egui::Vec2) -> f32 {
    let fract = |x: f32| x - x.floor();
    let lattice = |p: egui::Vec2| {
        let x = fract(p.x * 0.1031);
        let y = fract(p.y * 0.1031);
        let hash = x * (y + 33.33) + y * (x + 33.33) + x * (x + 33.33);
        fract((x + y + 2.0 * hash) * (x + hash))
    };
    let cell = vec2(p.x.floor(), p.y.floor());
    let x = smooth(0.0, 1.0, p.x - cell.x);
    let y = smooth(0.0, 1.0, p.y - cell.y);
    egui::lerp(
        egui::lerp(lattice(cell)..=lattice(cell + vec2(1.0, 0.0)), x)
            ..=egui::lerp(
                lattice(cell + vec2(0.0, 1.0))..=lattice(cell + vec2(1.0, 1.0)),
                x,
            ),
        y,
    )
}

fn smooth(min: f32, max: f32, value: f32) -> f32 {
    let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
