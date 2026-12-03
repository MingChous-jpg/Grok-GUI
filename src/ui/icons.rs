//! Grok marks and Lucide SVGs, rasterized at the current window DPI.
//! The in-app brand mark and wordmark are rasterized at the current DPI.

use super::theme;
use egui::{Color32, ColorImage, Id, Rect, Response, Sense, Stroke, TextureHandle, Ui, Vec2};

const MARK: &str = include_str!("../../assets/grok.svg");
const WORDMARK: &str = include_str!("../../assets/grok-text.svg");

fn paint_brand(ui: &mut Ui, rect: Rect, wordmark: bool) {
    use resvg::{tiny_skia, usvg, usvg::TreeParsing};

    if !ui.is_rect_visible(rect) {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let width = (rect.width() * ppp).round().max(1.0) as u32;
    let height = (rect.height() * ppp).round().max(1.0) as u32;
    let id = Id::new(("grok_brand", wordmark, width, height));
    let cached = ui.ctx().data(|data| data.get_temp::<TextureHandle>(id));
    let texture = cached.unwrap_or_else(|| {
        let svg = if wordmark { WORDMARK } else { MARK };
        let svg = svg
            .replace("currentColor", "#ffffff")
            .replace("height=\"1em\"", "height=\"24\"")
            .replace("width=\"1em\"", "width=\"24\"");
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("bundled Grok SVG");
        let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("Grok logo dimensions");
        let scale =
            (width as f32 / if wordmark { 63.0 } else { 24.0 }).min(height as f32 / 24.0) * 0.92;
        let x = (width as f32 - scale * if wordmark { 63.0 } else { 24.0 }) * 0.5;
        let y = (height as f32 - scale * 24.0) * 0.5;
        let transform = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, x, y);
        resvg::Tree::from_usvg(&tree).render(transform, &mut pixmap.as_mut());
        let image =
            ColorImage::from_rgba_premultiplied([width as usize, height as usize], pixmap.data());
        let texture = ui.ctx().load_texture(
            "grok_svg",
            image,
            egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    });
    let size = egui::vec2(width as f32 / ppp, height as f32 / ppp);
    let min = ((rect.center().to_vec2() - size * 0.5) * ppp).round() / ppp;
    let rect = Rect::from_min_size(min.to_pos2(), size);
    egui::Image::new((texture.id(), size))
        .tint(theme::TEXT())
        .paint_at(ui, rect);
}

pub fn paint_logo(ui: &mut Ui, rect: Rect) {
    paint_brand(ui, rect, false);
}

pub fn grok_wordmark(ui: &mut Ui, height: f32) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(height * 63.0 / 24.0, height), Sense::hover());
    paint_brand(ui, rect, true);
}

/// Grok brand mark (sidebar header, empty chat, assistant avatar).
pub fn grok_logo(ui: &mut Ui, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_logo(ui, rect);
    resp
}

/// Assistant avatar: full Grok logo (no circular plate).
pub fn grok_avatar(ui: &mut Ui, size: f32) {
    let _ = grok_logo(ui, size);
}

/// User avatar: custom image (circular) or letter badge.
pub fn user_avatar(ui: &mut Ui, size: f32, letter: &str) {
    user_avatar_ex(ui, size, letter, None);
}

/// User avatar with optional local image path (png/jpg/…); falls back to letter.
pub fn user_avatar_ex(ui: &mut Ui, size: f32, letter: &str, image_path: Option<&str>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let r = size * 0.5;
    let painter = ui.painter();
    // Soft drop
    if theme::is_dark() {
        painter.circle_filled(
            rect.center() + Vec2::new(0.0, 1.0),
            r,
            Color32::from_black_alpha(50),
        );
    }

    if let Some(path) = image_path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(tex) = load_user_avatar_texture(ui.ctx(), path) {
            egui::Image::new((tex.id(), rect.size()))
                .corner_radius(size * 0.5)
                .paint_at(ui, rect);
            painter.circle_stroke(rect.center(), r - 0.5, Stroke::new(1.0, theme::BORDER()));
            return;
        }
    }

    painter.circle_filled(rect.center(), r, theme::HOVER());
    let glyph = if letter.is_empty() {
        crate::i18n::t().me
    } else {
        letter
    };
    let ch: String = glyph.chars().take(1).collect();
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        ch,
        egui::FontId::proportional((size * 0.44).clamp(11.0, 16.0)),
        theme::TEXT_2(),
    );
}

fn load_user_avatar_texture(ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
    use std::path::Path;
    let p = Path::new(path);
    if !p.is_file() {
        return None;
    }
    // Cache key includes path + mtime so edits refresh
    let mtime = std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let id = Id::new(("user_avatar_tex", path, mtime));
    if let Some(tex) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(tex);
    }
    let bytes = std::fs::read(p).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    // Center-crop to square for circular avatars
    let side = w.min(h);
    let x0 = (w.saturating_sub(side)) / 2;
    let y0 = (h.saturating_sub(side)) / 2;
    let mut square = image::RgbaImage::new(side as u32, side as u32);
    for yy in 0..side {
        for xx in 0..side {
            square.put_pixel(
                xx as u32,
                yy as u32,
                *img.get_pixel((x0 + xx) as u32, (y0 + yy) as u32),
            );
        }
    }
    // Downscale if huge (keep UI snappy)
    let rgba = if side > 256 {
        image::DynamicImage::ImageRgba8(square)
            .resize_exact(256, 256, image::imageops::FilterType::Triangle)
            .to_rgba8()
    } else {
        square
    };
    let (tw, th) = (rgba.width() as usize, rgba.height() as usize);
    let color = ColorImage::from_rgba_unmultiplied([tw, th], rgba.as_raw());
    let tex = ctx.load_texture(
        format!("user_avatar_{mtime}"),
        color,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Icon button: soft hover, optically centered glyph.
pub fn icon_btn(ui: &mut Ui, kind: IconKind, tip: &str) -> Response {
    icon_btn_selected(ui, kind, tip, false)
}

pub fn icon_btn_selected(ui: &mut Ui, kind: IconKind, tip: &str, selected: bool) -> Response {
    icon_button(ui, kind, tip, selected).on_hover_text(tip)
}

pub fn rail_button(ui: &mut Ui, kind: IconKind, tip: &str, selected: bool) -> Response {
    let response = icon_button(ui, kind, tip, selected);
    rail_tooltip(&response, tip);
    response
}

pub fn rail_tooltip(response: &Response, tip: &str) {
    let ctx = &response.ctx;
    let id = response.id.with("rail_tooltip");
    if !response.hovered() || ctx.memory(|memory| memory.any_popup_open()) {
        ctx.data_mut(|data| data.remove::<f64>(id));
        return;
    }
    let now = ctx.input(|input| input.time);
    let since = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(id, || now));
    let remaining = f64::from(ctx.style().interaction.tooltip_delay) - (now - since);
    if remaining > 0.0 {
        ctx.request_repaint_after_secs(remaining as f32);
        return;
    }
    let viewport = ctx.screen_rect().shrink(8.0);
    egui::Area::new(id)
        .order(egui::Order::Tooltip)
        .fixed_pos(egui::pos2(response.rect.right() + 8.0, response.rect.top()))
        .constrain_to(viewport)
        .interactable(false)
        .fade_in(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(tip);
            });
        });
}

fn icon_button(ui: &mut Ui, kind: IconKind, tip: &str, selected: bool) -> Response {
    let size = theme::ICON_BTN;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tip));
    if ui.is_rect_visible(rect) {
        if selected {
            ui.painter().rect_filled(rect, 8.0, theme::SELECTED());
        }
        let rect = super::glass::control(ui, &resp, rect);
        let color = if selected || resp.hovered() {
            theme::TEXT()
        } else {
            theme::TEXT_2()
        };
        // 16px optical box inside 28px hit target (~57% fill)
        let glyph = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.58));
        draw_kind(ui, kind, glyph, color);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn labeled_ghost_btn(ui: &mut Ui, kind: IconKind, label: &str) -> Response {
    let color = if ui.is_enabled() {
        theme::TEXT_2()
    } else {
        theme::TEXT_3()
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.into(), egui::FontId::proportional(12.0), color);
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(galley.size().x + 38.0, theme::ICON_BTN),
        Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let rect = super::glass::control(ui, &response, rect);
    let mark = Rect::from_center_size(
        egui::pos2(rect.left() + 15.0, rect.center().y),
        Vec2::splat(14.0),
    );
    draw_kind(ui, kind, mark, color);
    ui.painter().galley(
        egui::pos2(rect.left() + 27.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, Hash)]
pub enum IconKind {
    Plus,
    Home,
    Compose,
    Settings,
    Share,
    Sidebar,
    SidebarOpen,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronRightSmall,
    Folder,
    Refresh,
    Power,
    Paperclip,
    Send,
    Logs,
    Usage,
    Copy,
    Branch,
    Trash,
    Pin,
    More,
    Archive,
    Sun,
    Moon,
    Search,
    Close,
    Check,
    Dot,
    Code,
    Book,
    Wrench,
    Warning,
    AlertTriangle,
    ChevronUp,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    Compass,
    Monitor,
    Terminal,
    Sliders,
    Info,
    Puzzle,
    Palette,
}

impl IconKind {
    fn svg(self) -> &'static str {
        use IconKind::*;
        match self {
            Plus => include_str!("../../assets/lucide/plus.svg"),
            Home => include_str!("../../assets/lucide/house.svg"),
            Compose => include_str!("../../assets/lucide/square-pen.svg"),
            Settings => include_str!("../../assets/lucide/settings.svg"),
            Share => include_str!("../../assets/lucide/share-2.svg"),
            Sidebar => include_str!("../../assets/lucide/panel-left.svg"),
            SidebarOpen => include_str!("../../assets/lucide/panel-left-close.svg"),
            ChevronLeft => include_str!("../../assets/lucide/chevron-left.svg"),
            ChevronRight => include_str!("../../assets/lucide/chevron-right.svg"),
            ChevronDown => include_str!("../../assets/lucide/chevron-down.svg"),
            ChevronRightSmall => include_str!("../../assets/lucide/chevron-right.svg"),
            Folder => include_str!("../../assets/lucide/folder.svg"),
            Refresh => include_str!("../../assets/lucide/refresh-cw.svg"),
            Power => include_str!("../../assets/lucide/power.svg"),
            Paperclip => include_str!("../../assets/lucide/paperclip.svg"),
            Send => include_str!("../../assets/lucide/arrow-up.svg"),
            Logs => include_str!("../../assets/lucide/list.svg"),
            Usage => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3v17a1 1 0 0 0 1 1h17M8 16v-3m5 3V8m5 8V5"/></svg>"#,
            Copy => include_str!("../../assets/lucide/copy.svg"),
            Branch => include_str!("../../assets/chat-fork.svg"),
            Trash => include_str!("../../assets/lucide/trash-2.svg"),
            Pin => include_str!("../../assets/lucide/pin.svg"),
            More => include_str!("../../assets/lucide/ellipsis.svg"),
            Archive => include_str!("../../assets/lucide/archive.svg"),
            Sun => include_str!("../../assets/lucide/sun.svg"),
            Moon => include_str!("../../assets/lucide/moon.svg"),
            Search => include_str!("../../assets/lucide/search.svg"),
            Close => include_str!("../../assets/lucide/x.svg"),
            Check => include_str!("../../assets/lucide/check.svg"),
            Dot => include_str!("../../assets/lucide/circle.svg"),
            Code => include_str!("../../assets/lucide/code-xml.svg"),
            Book => include_str!("../../assets/lucide/file-text.svg"),
            Wrench => include_str!("../../assets/lucide/wrench.svg"),
            Warning => include_str!("../../assets/lucide/circle-help.svg"),
            AlertTriangle => include_str!("../../assets/lucide/triangle-alert.svg"),
            ChevronUp => include_str!("../../assets/lucide/chevron-down.svg"),
            ArrowUp => include_str!("../../assets/lucide/arrow-up.svg"),
            ArrowDown => include_str!("../../assets/lucide/arrow-down.svg"),
            ArrowLeft => include_str!("../../assets/lucide/arrow-left.svg"),
            Compass => include_str!("../../assets/lucide/compass.svg"),
            Monitor => include_str!("../../assets/lucide/monitor.svg"),
            Terminal => include_str!("../../assets/lucide/terminal.svg"),
            Sliders => include_str!("../../assets/lucide/sliders-horizontal.svg"),
            Info => include_str!("../../assets/lucide/info.svg"),
            Puzzle => include_str!("../../assets/lucide/puzzle.svg"),
            Palette => include_str!("../../assets/lucide/palette.svg"),
        }
    }
}

fn draw_kind(ui: &mut Ui, kind: IconKind, rect: Rect, color: Color32) {
    use resvg::{tiny_skia, usvg, usvg::TreeParsing};

    if !ui.is_rect_visible(rect) {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let px = (rect.size().min_elem() * ppp).round().max(1.0) as u32;
    let key = Id::new(("lucide", kind, px));
    let cached = ui.ctx().data(|data| data.get_temp::<TextureHandle>(key));
    let texture = cached.unwrap_or_else(|| {
        let svg = kind
            .svg()
            .replace("currentColor", "#ffffff")
            .replace("stroke-width=\"2\"", "stroke-width=\"1.7\"");
        let tree =
            usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("bundled Lucide SVG");
        let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("Lucide icon dimensions");
        let scale = px as f32 / 24.0;
        let transform = if matches!(kind, IconKind::ChevronUp) {
            tiny_skia::Transform::from_row(scale, 0.0, 0.0, -scale, 0.0, px as f32)
        } else {
            tiny_skia::Transform::from_scale(scale, scale)
        };
        resvg::Tree::from_usvg(&tree).render(transform, &mut pixmap.as_mut());
        let image = ColorImage::from_rgba_premultiplied([px as usize; 2], pixmap.data());
        let texture = ui
            .ctx()
            .load_texture("lucide_svg", image, egui::TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(key, texture.clone()));
        texture
    });
    let size = Vec2::splat(px as f32 / ppp);
    let min = ((rect.center().to_vec2() - size * 0.5) * ppp).round() / ppp;
    egui::Image::new((texture.id(), size))
        .tint(color)
        .paint_at(ui, Rect::from_min_size(min.to_pos2(), size));
}

/// Paint icon inside an already-allocated rect (for custom rows).
pub fn paint_in(ui: &mut Ui, kind: IconKind, rect: Rect, color: Color32) {
    // Keep a little inset so strokes aren't clipped
    let r = if rect.width() > 10.0 {
        rect.shrink(0.5)
    } else {
        rect
    };
    draw_kind(ui, kind, r, color);
}

/// Small folder icon for project rows.
pub fn folder_glyph(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        draw_kind(ui, IconKind::Folder, rect.shrink(0.5), color);
    }
}

/// Small chevron for collapse state.
pub fn chevron_glyph(ui: &mut Ui, size: f32, collapsed: bool, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let k = if collapsed {
            IconKind::ChevronRightSmall
        } else {
            IconKind::ChevronDown
        };
        draw_kind(ui, k, rect.shrink(1.0), color);
    }
}
