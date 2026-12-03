use super::{glass_optics, theme};
use egui::{
    Color32, Frame, InnerResponse, Margin, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke,
    StrokeKind, Ui,
};

#[derive(Clone, Copy)]
pub struct GlassFrame {
    pub radius: u8,
    pub margin: Margin,
    pub opacity: [u8; 2],
    pub rim: [u8; 2],
    pub highlight: [u8; 2],
    pub shadow: [u8; 2],
    pub shadow_blur: u8,
    pub blur: f32,
    pub thickness: f32,
    pub refraction: f32,
    pub dispersion: f32,
}

impl GlassFrame {
    pub const FLOATING: Self = Self {
        radius: 20,
        margin: Margin::symmetric(16, 12),
        opacity: [224, 212],
        rim: [27, 21],
        highlight: [230, 59],
        shadow: [29, 67],
        shadow_blur: 22,
        blur: 6.5,
        thickness: 9.0,
        refraction: 8.0,
        dispersion: 0.0,
    };
    pub const CARD: Self = Self {
        radius: 16,
        margin: Margin::same(16),
        opacity: [191, 169],
        rim: [22, 18],
        highlight: [203, 47],
        shadow: [14, 36],
        shadow_blur: 12,
        blur: 4.0,
        thickness: 6.5,
        refraction: 5.0,
        dispersion: 0.0,
    };
    pub const DENSE: Self = Self {
        radius: 12,
        margin: Margin::ZERO,
        opacity: [239, 236],
        rim: [27, 23],
        shadow: [0, 0],
        shadow_blur: 0,
        ..Self::CARD
    };
    pub const INSET: Self = Self {
        radius: 12,
        margin: Margin::symmetric(9, 5),
        opacity: [147, 159],
        rim: [0, 0],
        highlight: [150, 31],
        shadow: [0, 0],
        shadow_blur: 0,
        blur: 2.5,
        thickness: 3.5,
        refraction: 2.0,
        dispersion: 0.0,
    };
    pub const MENU: Self = Self {
        radius: 16,
        margin: Margin::same(12),
        opacity: [247, 245],
        rim: [30, 23],
        highlight: [225, 54],
        shadow: [33, 78],
        shadow_blur: 25,
        blur: 8.0,
        thickness: 9.0,
        refraction: 7.0,
        dispersion: 0.0,
    };

    pub fn frame(self, focused: bool, hover: f32) -> Frame {
        let dark = theme::is_dark();
        let i = usize::from(dark);
        let tint = theme::SURFACE();
        let border = if focused {
            theme::alpha(theme::ACCENT(), 170)
        } else if dark {
            Color32::from_white_alpha(self.rim[i])
        } else {
            Color32::from_black_alpha(self.rim[i])
        };
        Frame::NONE
            .inner_margin(self.margin)
            .corner_radius(self.radius)
            .fill(Color32::from_rgba_unmultiplied(
                tint.r(),
                tint.g(),
                tint.b(),
                self.opacity[i].saturating_add((hover * 24.0) as u8),
            ))
            // Keep geometry fixed even for a transparent rim.
            .stroke(Stroke::new(1.0, border))
            .shadow(Shadow {
                offset: [0, 4],
                blur: self.shadow_blur,
                spread: 0,
                color: Color32::from_black_alpha(self.shadow[i]),
            })
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        self.show_with(ui, Sense::hover(), false, add)
    }

    pub fn show_with<R>(
        self,
        ui: &mut Ui,
        sense: Sense,
        focused: bool,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> InnerResponse<R> {
        let mut prepared = self.frame(false, 0.0).begin(ui);
        let sheen = ui.painter().add(Shape::Noop);
        let inner = add(&mut prepared.content_ui);
        let layout = prepared.allocate_space(ui);
        let response = if sense == Sense::click() {
            ui.interact(layout.rect, layout.id, sense)
        } else {
            layout
        };
        let rect = prepared.frame.widget_rect(prepared.content_ui.min_rect());
        let pointer = ui.ctx().pointer_hover_pos();
        let hover = ui.ctx().animate_bool_with_time(
            response.id.with("glass_hover"),
            ui.is_enabled()
                && pointer.is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p)),
            if theme::reduced_motion(ui.ctx()) {
                0.075
            } else {
                0.16
            },
        );
        prepared.frame = self.frame(focused || response.has_focus(), hover);
        if ui.is_rect_visible(rect) {
            let sample =
                self.optical_shape(ui.ctx(), prepared.frame, rect, pointer, hover, ui.opacity());
            if let Some(sample) = sample {
                prepared.frame.fill = Color32::TRANSPARENT;
                ui.painter().set(sheen, sample);
            } else {
                ui.painter().set(sheen, self.sheen(rect, pointer, hover));
            }
        }
        prepared.paint(ui);
        InnerResponse::new(inner, response)
    }

    fn optical_shape(
        self,
        ctx: &egui::Context,
        frame: Frame,
        rect: Rect,
        pointer: Option<Pos2>,
        hover: f32,
        opacity: f32,
    ) -> Option<Shape> {
        glass_optics::shape(
            ctx,
            rect,
            glass_optics::Material {
                radius: frame.corner_radius,
                blur: self.blur,
                thickness: self.thickness,
                refraction: self.refraction,
                dispersion: self.dispersion,
                tint: frame.fill,
                highlight: f32::from(self.highlight[usize::from(theme::is_dark())]) / 255.0,
                pointer: pointer.unwrap_or(rect.center()),
                hover: if theme::reduced_motion(ctx) {
                    0.0
                } else {
                    hover
                },
                opacity,
            },
        )
    }

    fn sheen(self, rect: Rect, pointer: Option<Pos2>, hover: f32) -> Shape {
        let inset = 1.65;
        let edge = rect.shrink(inset);
        let radius =
            (f32::from(self.radius).min(rect.height().min(rect.width()) * 0.5) - inset).max(0.0);
        if !edge.is_positive() || radius < 1.0 {
            return Shape::Noop;
        }

        // Sample the same rounded rectangle as the frame, inset by more than
        // the highlight stroke. Each arc is tangent to the adjacent edge.
        let mut points = Vec::with_capacity(24);
        for (center, start) in [
            (edge.left_top() + egui::vec2(radius, radius), 180.0_f32),
            (edge.right_top() + egui::vec2(-radius, radius), 270.0),
        ] {
            for step in 0..=6 {
                let angle = (start + step as f32 * 15.0).to_radians();
                points.push(center + egui::vec2(angle.cos(), angle.sin()) * radius);
            }
        }
        let mut mesh = egui::Mesh::default();
        let center = pointer.unwrap_or(rect.center()).x;
        let strength = f32::from(self.highlight[usize::from(theme::is_dark())]);
        // Subdivide the straight top edge so the pointer light moves smoothly.
        let top_left = points[6].x;
        let top_right = points[7].x;
        for step in (1..12).rev() {
            points.insert(
                7,
                egui::pos2(
                    egui::lerp(top_left..=top_right, step as f32 / 12.0),
                    edge.top(),
                ),
            );
        }
        for (i, p) in points.iter().enumerate() {
            let j = i as f32 / (points.len() - 1) as f32;
            let fade = (j * 5.0).min((1.0 - j) * 5.0).clamp(0.0, 1.0);
            let glow = 1.0 - ((p.x - center).abs() / (rect.width() * 0.55).max(1.0)).min(1.0);
            let alpha = (strength * fade * (0.44 + hover * glow * 0.56)) as u8;
            mesh.colored_vertex(*p, Color32::from_white_alpha(alpha));
            mesh.colored_vertex(
                egui::pos2(p.x.clamp(edge.left() + 0.8, edge.right() - 0.8), p.y + 1.3),
                Color32::TRANSPARENT,
            );
            if i > 0 {
                let n = i as u32 * 2;
                mesh.add_triangle(n - 2, n, n - 1);
                mesh.add_triangle(n - 1, n, n + 1);
            }
        }
        Shape::mesh(mesh)
    }
}

pub fn initialize(ctx: &egui::Context, gl: Option<&eframe::glow::Context>) {
    glass_optics::initialize(ctx, gl);
}

pub fn shutdown(ctx: &egui::Context, gl: &eframe::glow::Context) {
    glass_optics::shutdown(ctx, gl);
}

pub trait GlassWindow {
    fn show_glass<R>(
        self,
        ctx: &egui::Context,
        frame: Frame,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> Option<InnerResponse<Option<R>>>;
}

impl GlassWindow for egui::Window<'_> {
    fn show_glass<R>(
        self,
        ctx: &egui::Context,
        frame: Frame,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> Option<InnerResponse<Option<R>>> {
        if !glass_optics::available(ctx) {
            return self.frame(frame).show(ctx, content);
        }
        let mut lens = None;
        let shown = self
            .frame(frame.fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                if ui.is_visible() {
                    let painter = ctx.layer_painter(ui.layer_id());
                    let slot = painter.add(Shape::Noop);
                    let hover = ctx.animate_bool_with_time(
                        ui.id().with("window_glass_hover"),
                        ctx.pointer_hover_pos()
                            .is_some_and(|p| ui.max_rect().contains(p)),
                        0.16,
                    );
                    lens = Some((painter, slot, hover, ui.opacity()));
                }
                content(ui)
            });
        if let (Some(window), Some((painter, slot, hover, opacity))) = (&shown, lens) {
            let rect = window.response.rect;
            if let Some(shape) = GlassFrame::MENU.optical_shape(
                ctx,
                frame,
                rect,
                ctx.pointer_hover_pos(),
                hover,
                opacity,
            ) {
                painter.set(slot, shape);
            }
        }
        shown
    }
}

pub fn menu_contents<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let layer = ui.layer_id();
    if !glass_optics::available(&ctx) || !ui.is_visible() {
        return add(ui);
    }
    // egui's popup frame is reserved before the menu's first item is laid out.
    let frame_slot = ctx.graphics(|layers| layers.get(layer).map(|list| list.next_idx().0));
    let frame_slot = frame_slot.and_then(|index| index.checked_sub(1));
    let pointer = ctx.pointer_hover_pos();
    let hover = ctx.animate_bool_with_time(
        ui.id().with("menu_glass_hover"),
        ui.ui_contains_pointer(),
        0.16,
    );
    let opacity = ui.opacity();
    let result = add(ui);
    if let Some(index) = frame_slot {
        // Frame::end fills its slot after this closure returns. Repaint it once
        // the owner has finished laying out and painting the menu.
        let requests = egui::Id::new("glass_menu_frames");
        ctx.data_mut(|data| {
            let mut frames = data
                .remove_temp::<Vec<MenuFrame>>(requests)
                .unwrap_or_default();
            frames.push(MenuFrame {
                layer,
                index,
                pointer,
                hover,
                opacity,
            });
            data.insert_temp(requests, frames);
        });
    }
    result
}

#[derive(Clone)]
struct MenuFrame {
    layer: egui::LayerId,
    index: usize,
    pointer: Option<Pos2>,
    hover: f32,
    opacity: f32,
}

pub fn paint_menus(ctx: &egui::Context) {
    let requests = egui::Id::new("glass_menu_frames");
    let frames = ctx
        .data_mut(|data| data.remove_temp::<Vec<MenuFrame>>(requests))
        .unwrap_or_default();
    for menu in frames {
        let slot = egui::layers::ShapeIdx(menu.index);
        let shape = ctx.graphics(|layers| {
            let shape = &layers.get(menu.layer)?.all_entries().nth(menu.index)?.shape;
            let face = match shape {
                Shape::Rect(face) => face,
                Shape::Vec(items) => match items.last()? {
                    Shape::Rect(face) => face,
                    _ => return None,
                },
                _ => return None,
            };
            Some((face.rect, face.corner_radius, face.fill))
        });
        let Some((rect, radius, fill)) = shape else {
            continue;
        };
        let frame = Frame::NONE.fill(fill).corner_radius(radius);
        if let Some(optical) =
            GlassFrame::MENU.optical_shape(ctx, frame, rect, menu.pointer, menu.hover, menu.opacity)
        {
            ctx.graphics_mut(|layers| {
                let Some(list) = layers.get_mut(menu.layer) else {
                    return;
                };
                list.mutate_shape(slot, |entry| {
                    let mut original = std::mem::replace(&mut entry.shape, Shape::Noop);
                    let face = match &mut original {
                        Shape::Rect(face) => Some(face),
                        Shape::Vec(items) => match items.last_mut() {
                            Some(Shape::Rect(face)) => Some(face),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(face) = face {
                        face.fill = Color32::TRANSPARENT;
                    }
                    entry.shape = Shape::Vec(vec![original, optical]);
                });
            });
        }
    }
}

pub fn control(ui: &Ui, response: &Response, rect: Rect) -> Rect {
    let reduced = theme::reduced_motion(ui.ctx());
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || response.is_pointer_button_down_on(),
        if reduced { 0.065 } else { 0.14 },
    );
    let press = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        if reduced { 0.065 } else { 0.12 },
    );
    let rect = rect.shrink(if reduced { 0.0 } else { press * 1.4 });
    if hover > 0.0 {
        ui.painter().rect_filled(
            rect,
            10,
            theme::alpha(theme::HOVER(), (hover * (178.0 + 60.0 * press)) as u8),
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            10,
            Stroke::new(1.0, theme::ACCENT()),
            StrokeKind::Inside,
        );
    }
    rect
}
