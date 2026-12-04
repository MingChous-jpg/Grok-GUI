use super::{desktop::tr, icons::IconKind, settings::workspace_nav, theme, widgets};
use crate::{
    provider_billing::{Balance, BalanceKind},
    providers::{Backend, Model, Provider, Providers, CLI},
    usage::{self, Analytics, HeatRange, Ledger, Outcome, Range, Rates, Request, Totals},
};
use chrono::{Datelike, Days, Local, NaiveDate};
use egui::{
    pos2, vec2, Align, Align2, Color32, FontId, Frame, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui,
};
use std::f32::consts::TAU;

pub fn title() -> &'static str {
    tr("Usage", "用量")
}

#[derive(Default)]
pub struct Page {
    range: Range,
    heat: HeatRange,
    view: usize,
    chart: usize,
    by_tokens: bool,
    solid: bool,
    by_model: bool,
    demo: bool,
    request_page: usize,
    cache: Option<((u64, Range, NaiveDate, bool), Analytics)>,
    demo_data: Option<(NaiveDate, Vec<Request>)>,
    credits: Option<(u64, Vec<(String, Option<f64>)>)>,
}

pub enum PageAction {
    Refresh,
    Manage,
}

impl Page {
    pub fn nav(&mut self, ui: &mut Ui, back: bool) -> (bool, bool) {
        let mut manage = false;
        let back = workspace_nav(ui, "usage_nav", back, |ui| {
            if widgets::settings_nav_row(
                ui,
                IconKind::Usage,
                tr("Analytics", "统计"),
                self.view == 0,
            )
            .clicked()
            {
                self.view = 0;
            }
            if widgets::settings_nav_row(
                ui,
                IconKind::Logs,
                tr("Requests", "请求明细"),
                self.view == 1,
            )
            .clicked()
            {
                self.view = 1;
            }
            if widgets::settings_nav_row(
                ui,
                IconKind::Sliders,
                tr("Manage providers", "管理供应商"),
                false,
            )
            .clicked()
            {
                manage = true;
            }
            ui.add_space(12.0);
            if widgets::settings_nav_row(ui, IconKind::Code, tr("Demo data", "演示数据"), self.demo)
                .clicked()
            {
                self.demo = !self.demo;
                self.request_page = 0;
            }
        });
        (back, manage)
    }

    pub fn invalidate(&mut self) {
        self.cache = None;
        self.credits = None;
    }

    pub fn show_analytics(&mut self) {
        self.view = 0;
    }
    pub fn is_demo(&self) -> bool {
        self.demo
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        ledger: &Ledger,
        providers: &Providers,
        syncing: bool,
        sync_message: Option<&str>,
    ) -> Option<PageAction> {
        let today = Local::now().date_naive();
        let mut action = None;
        let width = ui.available_width();
        ScrollArea::vertical()
            .id_salt(("usage_page", self.view))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let margin = if width > 800.0 { 22 } else { 12 };
                Frame::NONE
                    .inner_margin(Margin::symmetric(margin, 19))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(title())
                                    .size(25.0)
                                    .strong()
                                    .color(theme::TEXT()),
                            );
                            select(
                                ui,
                                &mut self.view,
                                &[tr("Analytics", "统计"), tr("Requests", "请求明细")],
                            );
                            if self.demo {
                                ui.label(
                                    RichText::new(tr("Demo data", "演示数据"))
                                        .color(theme::WARNING())
                                        .size(11.0),
                                );
                            }
                            if width >= 620.0 {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if self.dates(ui, syncing) {
                                        action = Some(PageAction::Refresh);
                                    }
                                });
                            }
                        });
                        if width < 620.0 {
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                if self.dates(ui, syncing) {
                                    action = Some(PageAction::Refresh);
                                }
                            });
                        }
                        if !self.demo {
                            if syncing {
                                note(ui, tr("Refreshing provider billing…", "正在查询上游计费…"));
                            } else if let Some(message) = sync_message {
                                note(ui, message);
                            }
                        }
                        ui.add_space(12.0);
                        if self.demo
                            && !self
                                .demo_data
                                .as_ref()
                                .is_some_and(|(date, _)| *date == today)
                        {
                            self.demo_data = Some((today, usage::demo(today)));
                        }
                        let records = if self.demo {
                            &self.demo_data.as_ref().unwrap().1
                        } else {
                            &ledger.requests
                        };
                        let key = (ledger.revision, self.range, today, self.demo);
                        if !self.cache.as_ref().is_some_and(|(old, _)| *old == key) {
                            self.cache =
                                Some((key, Analytics::calculate(records, self.range, today)));
                        }
                        let analytics = &self.cache.as_ref().unwrap().1;
                        if self.view == 1 {
                            requests(ui, analytics, records, &mut self.request_page);
                            return;
                        }
                        if !self
                            .credits
                            .as_ref()
                            .is_some_and(|(revision, _)| *revision == ledger.revision)
                        {
                            self.credits = Some((
                                ledger.revision,
                                providers
                                    .entries
                                    .iter()
                                    .map(|p| {
                                        (
                                            p.id.clone(),
                                            usage::balance(
                                                p.balance,
                                                p.calibrated_at,
                                                &p.id,
                                                &ledger.requests,
                                            ),
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        let credits = &self.credits.as_ref().unwrap().1;
                        let current = if self.demo {
                            (money(Some(38.20)), "JOJO · 0.50x".to_owned())
                        } else if let Some(provider) = providers.current() {
                            let upstream = provider.upstream.as_ref();
                            let label = balance_label(
                                upstream.and_then(|s| s.balance.as_ref()),
                                balance(credits, &provider.id),
                            );
                            let origin = upstream.and_then(|s| s.balance.as_ref().map(|_| s.source.label()))
                                .unwrap_or(tr("Estimate", "本地估算"));
                            let rate = provider.effective_multiplier();
                            (label, format!("{} · {rate:.2}x · {origin}", provider.name))
                        } else {
                            ("—".to_owned(), "Grok CLI · 1.00x".to_owned())
                        };
                        summary(ui, &analytics.total, current);
                        ui.add_space(10.0);
                        trend(ui, analytics, today, self.range, &mut self.chart);
                        ui.add_space(10.0);
                        if ui.available_width() >= 710.0 {
                            ui.columns(2, |columns| {
                                heatmap(&mut columns[0], analytics, today, &mut self.heat);
                                models(
                                    &mut columns[1],
                                    analytics,
                                    &mut self.by_tokens,
                                    &mut self.solid,
                                );
                            });
                        } else {
                            heatmap(ui, analytics, today, &mut self.heat);
                            ui.add_space(10.0);
                            models(ui, analytics, &mut self.by_tokens, &mut self.solid);
                        }
                        ui.add_space(10.0);
                        if details(
                            ui,
                            analytics,
                            providers,
                            credits,
                            self.demo,
                            &mut self.by_model,
                        ) {
                            action = Some(PageAction::Manage);
                        }
                        ui.add_space(16.0);
                    });
            });
        action
    }

    fn dates(&mut self, ui: &mut Ui, syncing: bool) -> bool {
        let refresh = ui.add_enabled_ui(!syncing, |ui| {
            widgets::icon_text_button(ui, IconKind::Refresh, tr("Refresh", "刷新"))
                .on_hover_text(tr("Refresh requests and upstream balances", "刷新请求记录和上游余额"))
                .clicked()
        }).inner && !syncing;
        let values = [Range::Today, Range::Week, Range::Month, Range::All];
        let mut index = values
            .iter()
            .position(|&item| item == self.range)
            .unwrap_or(2);
        select(
            ui,
            &mut index,
            &[
                tr("Today", "今天"),
                tr("7 days", "7 天"),
                tr("30 days", "30 天"),
                tr("All", "全部"),
            ],
        );
        if self.range != values[index] {
            self.range = values[index];
            self.request_page = 0;
        }
        refresh
    }
}

fn card(ui: &mut Ui, inner: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(theme::SURFACE())
        .stroke(Stroke::new(1.0, theme::BORDER()))
        .corner_radius(12)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            inner(ui);
        });
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(15.0).strong().color(theme::TEXT()));
}
fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(11.0).color(theme::TEXT_2()));
}
fn select(ui: &mut Ui, value: &mut usize, labels: &[&str]) {
    let labels: Vec<_> = labels
        .iter()
        .map(|&label| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), FontId::proportional(11.0), theme::TEXT())
        })
        .collect();
    let width = labels
        .iter()
        .map(|label| label.size().x + 16.0)
        .sum::<f32>()
        + 4.0;
    let (track, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    ui.painter().rect_filled(track, 7, theme::SURFACE_2());
    let mut x = track.left() + 2.0;
    for (index, label) in labels.into_iter().enumerate() {
        let width = label.size().x + 16.0;
        let rect = Rect::from_min_size(pos2(x, track.top() + 2.0), vec2(width, 20.0));
        let id = ui.next_auto_id().with(index);
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = index == *value;
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::RadioButton,
                ui.is_enabled(),
                selected,
                label.text(),
            )
        });
        if selected || response.hovered() {
            ui.painter().rect_filled(
                rect,
                5,
                if selected {
                    theme::SELECTED()
                } else {
                    theme::HOVER()
                },
            );
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                5,
                Stroke::new(1.0_f32, theme::RING()),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().galley(
            rect.center() - label.size() * 0.5,
            label,
            if selected {
                theme::TEXT()
            } else {
                theme::TEXT_2()
            },
        );
        if response.clicked() {
            *value = index;
        }
        x += width;
    }
}

fn compact(value: u64) -> String {
    for (unit, name) in [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")] {
        if value >= unit {
            let value = format!("{:.1}", value as f64 / unit as f64);
            return format!("{}{name}", value.strip_suffix(".0").unwrap_or(&value));
        }
    }
    value.to_string()
}
fn money(value: Option<f64>) -> String {
    value.map_or_else(
        || "—".into(),
        |v| format!("{}{}{:.2}", if v < 0.0 { "-" } else { "" }, '$', v.abs()),
    )
}
fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{:.1}%", v * 100.0))
}
fn success(totals: &Totals) -> Option<f64> {
    (totals.calls > 0).then(|| totals.succeeded as f64 / totals.calls as f64)
}
fn balance(credits: &[(String, Option<f64>)], id: &str) -> Option<f64> {
    credits
        .iter()
        .find(|(key, _)| key == id)
        .and_then(|(_, credit)| *credit)
}

fn balance_label(upstream: Option<&Balance>, estimated: Option<f64>) -> String {
    let Some(upstream) = upstream else { return money(estimated) };
    if upstream.kind == BalanceKind::UnlimitedKey {
        return tr("Unlimited key", "Key 不限额度").to_owned();
    }
    format_balance_amount(upstream.amount, &upstream.unit)
}

fn format_balance_amount(amount: Option<f64>, unit: &str) -> String {
    if unit.eq_ignore_ascii_case("USD") {
        return money(amount);
    }
    amount.map_or_else(|| "—".to_owned(), |amount| format!("{amount:.2} {unit}"))
}

fn summary(ui: &mut Ui, totals: &Totals, current: (String, String)) {
    let values = [
        (
            tr("Estimated cost", "估算费用"),
            if totals.priced > 0 {
                format!("≈ {}", money(Some(totals.cost)))
            } else {
                "—".into()
            },
            tr("Provider rates × multiplier", "按供应商价格 × 倍率估算").to_owned(),
        ),
        (
            "Tokens",
            compact(totals.tokens.total()),
            format!(
                "{} {} · {} {}",
                compact(totals.tokens.input + totals.tokens.cache),
                tr("in", "输入"),
                compact(totals.tokens.output),
                tr("out", "输出")
            ),
        ),
        (
            tr("Cache hit", "缓存命中"),
            percent(totals.cache_hit()),
            format!("{} {}", tr("Read", "读取"), compact(totals.tokens.cache)),
        ),
        (
            tr("Requests", "调用"),
            totals.calls.to_string(),
            format!(
                "{} {} · {} {}",
                tr("Success", "成功率"),
                percent(success(totals)),
                tr("Failed", "失败"),
                totals.failed
            ),
        ),
        (
            tr("Average time", "平均耗时"),
            if totals.calls == 0 {
                "—".into()
            } else {
                format!(
                    "{:.1} s",
                    totals.millis as f64 / totals.calls as f64 / 1000.0
                )
            },
            format!("{} {}", totals.calls, tr("timed requests", "次请求计时")),
        ),
        (
            tr("Active balance", "当前供应商余额"),
            current.0,
            current.1,
        ),
    ];
    card(ui, |ui| {
        let width = ui.available_width();
        let columns = if width >= 810.0 {
            6
        } else if width >= 390.0 {
            3
        } else {
            2
        };
        for (row, chunk) in values.chunks(columns).enumerate() {
            if row > 0 {
                ui.separator();
            }
            ui.columns(columns, |cells| {
                for (index, (cell, (label, value, caption))) in
                    cells.iter_mut().zip(chunk).enumerate()
                {
                    let rect = cell.max_rect();
                    if index > 0 {
                        cell.painter().vline(
                            rect.left() - 4.0,
                            rect.top() + 3.0..=rect.top() + 57.0,
                            Stroke::new(1.0, theme::DIVIDER()),
                        );
                    }
                    note(cell, *label);
                    cell.label(
                        RichText::new(value)
                            .size(20.0)
                            .monospace()
                            .strong()
                            .color(theme::TEXT()),
                    );
                    let bad = row * columns + index == 3 && totals.failed > 0;
                    cell.label(RichText::new(caption).size(10.5).color(if bad {
                        theme::WARNING()
                    } else {
                        theme::TEXT_2()
                    }));
                }
            });
        }
    });
}

const PALETTE: [Color32; 8] = [
    Color32::from_rgb(92, 142, 245),
    Color32::from_rgb(36, 173, 156),
    Color32::from_rgb(155, 119, 230),
    Color32::from_rgb(222, 144, 62),
    Color32::from_rgb(221, 102, 143),
    Color32::from_rgb(53, 158, 210),
    Color32::from_rgb(135, 163, 80),
    Color32::from_rgb(153, 140, 127),
];

fn trend(ui: &mut Ui, analytics: &Analytics, today: NaiveDate, range: Range, mode: &mut usize) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, tr("Daily Token usage", "每日 Token 用量趋势"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                select(
                    ui,
                    mode,
                    &[
                        tr("Bars + line", "柱＋线"),
                        tr("Bars", "柱状"),
                        tr("Line", "折线"),
                    ],
                );
            });
        });
        ui.horizontal_wrapped(|ui| {
            for (color, label) in [
                (PALETTE[0], tr("Uncached input", "输入（未命中缓存）")),
                (PALETTE[1], tr("Cache reads", "缓存读取")),
                (PALETTE[2], tr("Output", "输出")),
                (theme::TEXT_2(), tr("Daily total", "每日总消耗")),
            ] {
                let mut entry = egui::text::LayoutJob::default();
                entry.append(
                    "●",
                    0.0,
                    egui::TextFormat::simple(egui::FontId::proportional(10.0), color),
                );
                entry.append(
                    label,
                    4.0,
                    egui::TextFormat::simple(egui::FontId::proportional(11.0), theme::TEXT_2()),
                );
                ui.add(egui::Label::new(entry).wrap_mode(egui::TextWrapMode::Extend));
            }
        });
        if let Some((peak, stats)) = analytics.days.iter().max_by_key(|(_, d)| d.tokens.total()) {
            note(
                ui,
                format!(
                    "{} {} · {} · {} {} · {} {}",
                    tr("Peak", "峰值"),
                    peak.format("%m-%d"),
                    compact(stats.tokens.total()),
                    analytics.days.len(),
                    tr("active days", "活跃天"),
                    tr("daily average", "日均"),
                    compact(analytics.total.tokens.total() / analytics.days.len() as u64)
                ),
            );
        }
        ui.add_space(3.0);
        let (bounds, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 156.0), Sense::hover());
        let plot = Rect::from_min_max(bounds.min + vec2(5.0, 10.0), bounds.max - vec2(52.0, 23.0));
        if !plot.is_finite() || !plot.is_positive() {
            return;
        }
        let start = range
            .start(today)
            .or_else(|| analytics.days.keys().next().copied())
            .unwrap_or(today);
        let span = ((today - start).num_days() + 1) as usize;
        let points = span.min(plot.width().max(1.0) as usize).max(1);
        let max = analytics
            .days
            .values()
            .map(|stats| stats.tokens.total())
            .max()
            .unwrap_or(0);
        let raw = (max as f32 / 4.0).max(1.0);
        let scale = 10.0_f32.powf(raw.log10().floor());
        let step = [1.0, 2.0, 2.5, 5.0, 10.0]
            .into_iter()
            .find(|v| v * scale >= raw)
            .unwrap_or(10.0)
            * scale;
        let y = |value| plot.bottom() - (value as f32 / (step * 4.0)).min(1.0) * plot.height();
        let paint = ui.painter();
        for tick in 0..=4 {
            let value = (tick as f32 * step) as u64;
            let yy = y(value);
            let mut x = plot.left();
            while x < plot.right() {
                paint.hline(
                    x..=(x + 4.0).min(plot.right()),
                    yy,
                    Stroke::new(1.0, theme::DIVIDER()),
                );
                x += 8.0;
            }
            paint.text(
                pos2(plot.right() + 8.0, yy),
                Align2::LEFT_CENTER,
                compact(value),
                FontId::monospace(10.0),
                theme::TEXT_2(),
            );
        }
        let slot = plot.width() / points as f32;
        let mut line = Vec::with_capacity(points);
        let mut days = Vec::with_capacity(points);
        let empty = Totals::default();
        let label_every = (45.0 / slot).ceil().max(1.0) as usize;
        for index in 0..points {
            let first = start + Days::new((index * span / points) as u64);
            let last = start + Days::new(((index + 1) * span / points - 1) as u64);
            let (day, stats) = if first == last {
                (first, analytics.days.get(&first).unwrap_or(&empty))
            } else {
                analytics
                    .days
                    .range(first..=last)
                    .max_by_key(|(_, stats)| stats.tokens.total())
                    .map_or((first, &empty), |(date, stats)| (*date, stats))
            };
            days.push((day, stats));
            let x = plot.left() + (index as f32 + 0.5) * slot;
            let mut total = 0;
            if *mode != 2 {
                let half = (slot * 0.33).clamp(0.5, 15.0);
                for (value, color) in [
                    (stats.tokens.input, PALETTE[0]),
                    (stats.tokens.cache, PALETTE[1]),
                    (stats.tokens.output, PALETTE[2]),
                ] {
                    if value > 0 {
                        let bar = Rect::from_min_max(
                            pos2(x - half, y(total + value)),
                            pos2(x + half, y(total)),
                        );
                        paint.rect_filled(bar, if bar.height() > 4.0 { 2 } else { 0 }, color);
                    }
                    total += value;
                }
            }
            line.push(pos2(x, y(stats.tokens.total())));
            if index % label_every == 0 {
                paint.text(
                    pos2(x.max(plot.left() + 16.0), plot.bottom() + 7.0),
                    Align2::CENTER_TOP,
                    day.format("%m-%d").to_string(),
                    FontId::monospace(9.0),
                    theme::TEXT_2(),
                );
            }
        }
        if *mode != 1 && max > 0 {
            if line.len() > 1 {
                paint.add(egui::Shape::line(
                    line.clone(),
                    Stroke::new(1.7, theme::TEXT_2()),
                ));
            }
            if points < 65 {
                for point in &line {
                    if point.y < plot.bottom() {
                        paint.circle_filled(*point, 2.3, theme::TEXT());
                    }
                }
            }
        }
        if let Some(pointer) = response.hover_pos().filter(|p| plot.contains(*p)) {
            let i = (((pointer.x - plot.left()) / slot) as usize).min(points - 1);
            let (day, stats) = days[i];
            paint.vline(line[i].x, plot.y_range(), Stroke::new(1.0, theme::TEXT_3()));
            response.on_hover_text_at_pointer(format!(
                "{day}\n{} {}\n{} {}\n{} {}\n{} {}\n{} {}",
                tr("Input", "输入"),
                stats.tokens.input,
                tr("Cache", "缓存读取"),
                stats.tokens.cache,
                tr("Output", "输出"),
                stats.tokens.output,
                tr("Total", "总计"),
                stats.tokens.total(),
                tr("Estimated", "估算费用"),
                money((stats.priced > 0).then_some(stats.cost)),
            ));
        } else if max == 0 {
            paint.text(
                plot.center(),
                Align2::CENTER_CENTER,
                tr("No metered requests in this range", "此范围暂无已计量请求"),
                FontId::proportional(12.0),
                theme::TEXT_2(),
            );
        }
    });
}

fn heatmap(ui: &mut Ui, analytics: &Analytics, today: NaiveDate, range: &mut HeatRange) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, tr("Usage heatmap", "用量热力图"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut index = match range {
                    HeatRange::Recent => 0,
                    HeatRange::Month => 1,
                    HeatRange::Year => 2,
                };
                select(
                    ui,
                    &mut index,
                    &[
                        tr("Last 30 days", "近 30 天"),
                        tr("This month", "本月"),
                        tr("This year", "今年"),
                    ],
                );
                *range = [HeatRange::Recent, HeatRange::Month, HeatRange::Year][index];
            });
        });
        ui.add_space(8.0);
        let start = range.start(today);
        let offset = start.weekday().num_days_from_monday() as usize;
        let count = ((today - start).num_days() + 1) as usize;
        let rows = if *range == HeatRange::Year { 7 } else { 3 };
        let width = ui.available_width();
        let columns = if rows == 7 {
            (count + offset).div_ceil(7)
        } else {
            // Fit more columns across wide cards while keeping short ranges compact.
            let max_columns = count.div_ceil(2).max(count.min(4));
            ((width / 32.0) as usize).clamp(count.div_ceil(3), max_columns)
        };
        let step = ((width - 2.0).max(1.0) / columns as f32)
            .min(if rows == 7 { 14.0 } else { 35.0 });
        let side = (step * 0.81).max(1.0);
        let max = analytics
            .all_days
            .range(start..=today)
            .map(|(_, day)| day.tokens.total())
            .max()
            .unwrap_or(1)
            .max(1);
        let colors = [
            theme::SURFACE_2(),
            Color32::from_rgb(45, 106, 112),
            Color32::from_rgb(35, 139, 131),
            Color32::from_rgb(32, 169, 150),
            Color32::from_rgb(48, 194, 156),
        ];
        let colors = if ui.visuals().dark_mode {
            colors
        } else {
            [
                Color32::from_rgb(234, 240, 241),
                Color32::from_rgb(194, 233, 225),
                Color32::from_rgb(140, 216, 202),
                Color32::from_rgb(74, 187, 167),
                Color32::from_rgb(23, 152, 129),
            ]
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, 106.0), Sense::hover());
        let origin = if rows == 7 {
            rect.min + vec2(1.0, ((rect.height() - rows as f32 * step) / 2.0).max(0.0))
        } else {
            let size = vec2(
                (columns - 1) as f32 * step + side,
                (count.div_ceil(columns) - 1) as f32 * step + side,
            );
            rect.center() - size / 2.0
        };
        let mut tip = None;
        for index in 0..count {
            let day = start + Days::new(index as u64);
            let (col, row) = if rows == 7 {
                ((index + offset) / 7, (index + offset) % 7)
            } else {
                (index % columns, index / columns)
            };
            let cell = Rect::from_min_size(
                origin + vec2(col as f32 * step, row as f32 * step),
                vec2(side, side),
            );
            let stats = analytics.all_days.get(&day);
            let amount = stats.map_or(0, |s| s.tokens.total());
            let level = if amount == 0 {
                0
            } else {
                ((amount as f64 / max as f64 * 4.0).ceil() as usize).clamp(1, 4)
            };
            ui.painter()
                .rect_filled(cell, if side > 8.0 { 3 } else { 1 }, colors[level]);
            if response
                .hover_pos()
                .is_some_and(|pointer| cell.contains(pointer))
            {
                tip = Some(format!(
                    "{day}\n{} {} · {} Tokens",
                    stats.map_or(0, |s| s.calls),
                    tr("requests", "次调用"),
                    amount
                ));
                ui.painter().rect_stroke(
                    cell,
                    2,
                    Stroke::new(1.0, theme::TEXT_2()),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if let Some(tip) = tip {
            response.on_hover_text_at_pointer(tip);
        }
        ui.horizontal(|ui| {
            note(
                ui,
                format!("{} — {}", start.format("%m-%d"), today.format("%m-%d")),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                note(ui, tr("More", "多"));
                for color in colors.into_iter().rev() {
                    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                    ui.painter().rect_filled(rect, 2, color);
                }
                note(ui, tr("Less", "少"));
            });
        });
    });
}

fn models(ui: &mut Ui, analytics: &Analytics, by_tokens: &mut bool, solid: &mut bool) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, tr("Model distribution", "模型调用占比"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut weight = usize::from(*by_tokens);
                select(ui, &mut weight, &[tr("Calls", "调用"), "Tokens"]);
                *by_tokens = weight == 1;
            });
        });
        ui.add_space(7.0);
        let shares = usage::shares(&analytics.models, *by_tokens);
        ui.horizontal_top(|ui| {
            let diameter = ui.available_width().clamp(75.0, 120.0);
            let (rect, response) = ui.allocate_exact_size(vec2(diameter, 106.0), Sense::click());
            let center = rect.center();
            let outer = (diameter * 0.43).min(49.0);
            let inner = if *solid { 0.0 } else { outer * 0.64 };
            let hover = response.hover_pos().and_then(|point| {
                let delta = point - center;
                (delta.length() >= inner && delta.length() <= outer + 2.0)
                    .then(|| (delta.angle() + TAU * 0.25).rem_euclid(TAU) / TAU)
            });
            if response.clicked() {
                *solid = !*solid;
            }
            if shares.is_empty() {
                ui.painter().circle_stroke(
                    center,
                    outer * 0.82,
                    Stroke::new(outer * 0.35, theme::SURFACE_2()),
                );
            }
            let mut position = 0.0;
            let mut tooltip = tr("Click to toggle donut / pie", "点击切换环形／饼图").to_owned();
            for (index, (name, stats, share)) in shares.iter().enumerate() {
                let end = position + *share as f32;
                let active = hover.is_some_and(|point| point >= position && point < end);
                let color = PALETTE[index % PALETTE.len()];
                let radius = outer + if active { 2.0 } else { 0.0 };
                let mut mesh = egui::Mesh::default();
                let segments = ((*share * 112.0).ceil() as u32).max(2);
                for step in 0..=segments {
                    let angle =
                        (position + (end - position) * step as f32 / segments as f32 - 0.25) * TAU;
                    let direction = vec2(angle.cos(), angle.sin());
                    let faint = egui::lerp(inner..=radius, 0.94);
                    for (r, shade) in [
                        (inner, color),
                        (faint, color),
                        (radius, color),
                        (radius + 0.8, Color32::TRANSPARENT),
                    ] {
                        mesh.colored_vertex(center + direction * r, shade);
                    }
                    if step > 0 {
                        let a = (step - 1) * 4;
                        for band in 0..3 {
                            mesh.add_triangle(a + band, a + band + 4, a + band + 1);
                            mesh.add_triangle(a + band + 1, a + band + 4, a + band + 5);
                        }
                    }
                }
                ui.painter().add(egui::Shape::mesh(mesh));
                if active {
                    tooltip = format!(
                        "{name} · {:.1}%\n{} {} · {} Tokens",
                        share * 100.0,
                        stats.calls,
                        tr("requests", "次调用"),
                        stats.tokens.total()
                    );
                }
                position = end;
            }
            if !*solid || shares.is_empty() {
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    compact(if *by_tokens {
                        analytics.total.tokens.total()
                    } else {
                        analytics.total.calls
                    }),
                    FontId::monospace(13.0),
                    theme::TEXT(),
                );
            }
            response.on_hover_text_at_pointer(tooltip);
            let width = ui.available_width().max(1.0);
            ui.allocate_ui_with_layout(vec2(width, 106.0), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .id_salt("model_legend")
                    .max_height(106.0)
                    .show(ui, |ui| {
                        if shares.is_empty() {
                            note(ui, tr("No model usage yet", "暂无模型用量"));
                        }
                        for (index, (name, stats, share)) in shares.iter().enumerate() {
                            let (row, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 22.0),
                                Sense::hover(),
                            );
                            let paint = ui.painter().with_clip_rect(row);
                            paint.circle_filled(
                                pos2(row.left() + 4.0, row.center().y),
                                3.0,
                                PALETTE[index % PALETTE.len()],
                            );
                            let figure = format!(
                                "{:.0}% · {}",
                                share * 100.0,
                                compact(if *by_tokens {
                                    stats.tokens.total()
                                } else {
                                    stats.calls
                                })
                            );
                            let figure = paint.layout_no_wrap(
                                figure,
                                FontId::monospace(10.0),
                                theme::TEXT_2(),
                            );
                            let right = row.right() - 5.0 - figure.size().x;
                            paint.galley(
                                pos2(right, row.center().y - figure.size().y / 2.0),
                                figure,
                                theme::TEXT_2(),
                            );
                            let label = egui::WidgetText::from(RichText::new(*name).size(11.0));
                            let label = label.into_galley(
                                ui,
                                Some(egui::TextWrapMode::Truncate),
                                (right - 20.0 - row.left()).max(1.0),
                                egui::TextStyle::Body,
                            );
                            paint.galley(
                                pos2(row.left() + 12.0, row.center().y - label.size().y / 2.0),
                                label,
                                theme::TEXT(),
                            );
                            response.on_hover_text(format!(
                                "{name}\n{} {} · {} Tokens",
                                stats.calls,
                                tr("requests", "次调用"),
                                stats.tokens.total()
                            ));
                        }
                    });
            });
        });
        note(
            ui,
            tr(
                "Click the chart to change its shape",
                "点击图表切换环形／饼图",
            ),
        );
    });
}

pub fn badge(ui: &mut Ui, label: &str) {
    Frame::NONE
        .fill(theme::SURFACE_2())
        .corner_radius(7)
        .inner_margin(Margin::symmetric(5, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .size(10.0)
                    .monospace()
                    .strong()
                    .color(theme::TEXT()),
            );
        });
}

fn details(
    ui: &mut Ui,
    data: &Analytics,
    providers: &Providers,
    credits: &[(String, Option<f64>)],
    demo: bool,
    by_model: &mut bool,
) -> bool {
    let mut manage = false;
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, tr("Breakdown", "明细"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                manage = widgets::icon_text_button(
                    ui,
                    IconKind::Sliders,
                    tr("Manage providers", "管理供应商"),
                )
                .clicked();
                let mut selected = usize::from(*by_model);
                select(
                    ui,
                    &mut selected,
                    &[tr("By provider", "按供应商"), tr("By model", "按模型")],
                );
                *by_model = selected == 1;
            });
        });
        ui.separator();
        let mut rows: Vec<(&str, &str, &Totals)> = if *by_model {
            data.models
                .iter()
                .map(|(name, totals)| ("", name.as_str(), totals))
                .collect()
        } else {
            data.providers
                .iter()
                .map(|(id, (name, totals))| (id.as_str(), name.as_str(), totals))
                .collect()
        };
        let empty = Totals::default();
        if !*by_model && !demo {
            for provider in &providers.entries {
                if !data.providers.contains_key(&provider.id) {
                    rows.push((&provider.id, &provider.name, &empty));
                }
            }
        }
        rows.sort_unstable_by(|a, b| b.2.calls.cmp(&a.2.calls).then(a.1.cmp(b.1)));
        if rows.is_empty() {
            note(
                ui,
                tr(
                    "Usage will appear after your first request.",
                    "首次请求完成后会在这里显示用量。",
                ),
            );
            return;
        }
        let columns = [
            if *by_model {
                tr("Model", "模型")
            } else {
                tr("Provider", "供应商")
            },
            tr("Share", "占比"),
            tr("Balance × rate", "余额与倍率"),
            tr("Calls", "调用"),
            "Tokens",
            tr("Cache hit", "缓存命中"),
            tr("Errors / success", "出错 / 成功率"),
        ];
        let cost_text = |text: RichText| {
            egui::WidgetText::from(text.size(11.0)).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                0.0,
                egui::TextStyle::Body,
            )
        };
        let cost_heading = cost_text(RichText::new(tr("Cost", "费用")).color(theme::TEXT_2()));
        let costs: Vec<_> = rows
            .iter()
            .map(|(_, _, total)| {
                cost_text(
                    RichText::new(money((total.priced > 0).then_some(total.cost)))
                        .monospace()
                        .color(theme::TEXT()),
                )
            })
            .collect();
        let cost_width = costs
            .iter()
            .fold(cost_heading.size().x, |width, cost| width.max(cost.size().x));
        let width = ui.available_width();
        ScrollArea::horizontal()
            .id_salt("usage_details")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Horizontal ScrollArea gives the last grid cell unlimited layout width.
                let table_right = ui.next_widget_position().x + width;
                egui::Grid::new("usage_breakdown")
                    .num_columns(8)
                    .striped(true)
                    .spacing(vec2(((width - 760.0) / 7.0).clamp(10.0, 32.0), 5.0))
                    .show(ui, |ui| {
                        for label in columns {
                            note(ui, label);
                        }
                        breakdown_cost_cell(ui, cost_heading, cost_width, table_right);
                        ui.end_row();
                        for ((id, name, total), cost) in rows.into_iter().zip(costs) {
                            let found = providers.entries.iter().find(|p| p.id == id);
                            let is_active = if demo {
                                id == "demo-jo"
                            } else {
                                id == providers.active
                            };
                            let mut amount = balance(credits, id);
                            let mut quota = found.and_then(|p| p.quota);
                            let mut multiplier = found.map(Provider::effective_multiplier);
                            let upstream = found.and_then(|p| p.upstream.as_ref());
                            let upstream_balance = upstream.and_then(|s| s.balance.as_ref());
                            if let Some(balance) = upstream_balance {
                                amount = balance.amount;
                                quota = balance.limit;
                            }
                            if demo {
                                if let Some((value, cap, rate)) = match id {
                                    "demo-jo" => Some((38.20, 50.0, 0.5)),
                                    "demo-ca" => Some((67.45, 100.0, 1.0)),
                                    "demo-xa" => Some((24.75, 60.0, 1.5)),
                                    _ => None,
                                } {
                                    amount = Some(value);
                                    quota = Some(cap);
                                    multiplier = Some(rate);
                                }
                            } else if id == CLI {
                                multiplier = Some(1.0);
                            }
                            ui.horizontal(|ui| {
                                if !*by_model {
                                    let initials = if demo && id == "demo-ca" {
                                        "CA".into()
                                    } else {
                                        found.map(Provider::initials).unwrap_or_else(|| {
                                            name.chars()
                                                .flat_map(char::to_uppercase)
                                                .take(2)
                                                .collect()
                                        })
                                    };
                                    badge(ui, &initials);
                                }
                                ui.label(
                                    RichText::new(widgets::truncate_chars(name, 23)).size(12.0),
                                )
                                .on_hover_text(name);
                                if is_active {
                                    ui.label(RichText::new("●").size(8.0).color(theme::SUCCESS()));
                                }
                            });
                            let share = if data.total.calls == 0 {
                                0.0
                            } else {
                                total.calls as f64 / data.total.calls as f64
                            };
                            ui.horizontal(|ui| {
                                mini_bar(ui, 29.0, share, theme::ACCENT());
                                mono(ui, format!("{:.0}%", share * 100.0), theme::TEXT_2());
                            });
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    let label = balance_label(upstream_balance, amount);
                                    let response = ui.label(RichText::new(label).monospace().color(theme::TEXT()));
                                    if let Some(snapshot) = upstream.filter(|s| s.balance.is_some()) {
                                        response.on_hover_text(format!("{} · {}", snapshot.source.label(), snapshot.fetched_at.with_timezone(&Local).format("%Y-%m-%d %H:%M")));
                                    }
                                    if let (Some(amount), Some(quota)) =
                                        (amount, quota.filter(|&q| q > 0.0))
                                    {
                                        mini_bar(ui, 37.0, amount / quota, theme::SUCCESS());
                                    }
                                });
                                if let Some(rate) = multiplier {
                                    badge(ui, &format!("{rate:.2}x"));
                                }
                            });
                            mono(ui, total.calls.to_string(), theme::TEXT());
                            mono(ui, compact(total.tokens.total()), theme::TEXT());
                            mono(ui, percent(total.cache_hit()), theme::TEXT_2());
                            mono(
                                ui,
                                format!("{} / {}", total.failed, percent(success(total))),
                                if total.failed > 0 {
                                    theme::WARNING()
                                } else {
                                    theme::TEXT_2()
                                },
                            );
                            breakdown_cost_cell(ui, cost, cost_width, table_right);
                            ui.end_row();
                        }
                    });
            });
    });
    manage
}

fn breakdown_cost_cell(
    ui: &mut Ui,
    text: std::sync::Arc<egui::Galley>,
    min_text_width: f32,
    table_right: f32,
) {
    const RIGHT_PADDING: f32 = 16.0;
    let width = (table_right - ui.next_widget_position().x).max(min_text_width + RIGHT_PADDING);
    ui.allocate_ui_with_layout(
        vec2(width, text.size().y),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(RIGHT_PADDING);
            ui.label(text);
        },
    );
}

fn mini_bar(ui: &mut Ui, width: f32, fraction: f64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 2, theme::SURFACE_2());
    ui.painter().rect_filled(
        Rect::from_min_size(rect.min, vec2(width * fraction.clamp(0.0, 1.0) as f32, 4.0)),
        2,
        color,
    );
}

fn mono(ui: &mut Ui, value: impl Into<String>, color: Color32) {
    ui.label(
        RichText::new(value.into())
            .monospace()
            .size(11.0)
            .color(color),
    );
}

fn requests(ui: &mut Ui, analytics: &Analytics, records: &[Request], page: &mut usize) {
    card(ui, |ui| {
        heading(ui, tr("Request history", "请求明细"));
        if analytics.requests.is_empty() {
            note(
                ui,
                tr("No requests in this time range.", "此时间范围内暂无请求。"),
            );
            return;
        }
        note(
            ui,
            tr(
                "Missing token or price reports are shown as —.",
                "未回传 Token 或未配置的价格显示为 —。",
            ),
        );
        let page_size = 24;
        let count = analytics.requests.len().div_ceil(page_size);
        *page = (*page).min(count - 1);
        ScrollArea::horizontal()
            .id_salt("usage_requests")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("requests_grid")
                    .num_columns(8)
                    .striped(true)
                    .spacing(vec2(13.0, 9.0))
                    .show(ui, |ui| {
                        for title in [
                            tr("Time", "时间"),
                            tr("Provider / model", "供应商 / 模型"),
                            tr("Status", "状态"),
                            tr("Input", "输入"),
                            tr("Cache", "缓存读取"),
                            tr("Output", "输出"),
                            tr("Duration", "耗时"),
                            tr("Estimated", "估算费用"),
                        ] {
                            note(ui, title);
                        }
                        ui.end_row();
                        for &row in analytics
                            .requests
                            .iter()
                            .skip(*page * page_size)
                            .take(page_size)
                        {
                            let record = &records[row];
                            mono(
                                ui,
                                record
                                    .at
                                    .with_timezone(&Local)
                                    .format("%m-%d %H:%M:%S")
                                    .to_string(),
                                theme::TEXT_2(),
                            );
                            ui.label(format!("{} / {}", record.provider, record.model));
                            let (name, color) = match record.outcome {
                                Outcome::Success => (tr("Success", "成功"), theme::SUCCESS()),
                                Outcome::Failed => (tr("Failed", "失败"), theme::WARNING()),
                                Outcome::Cancelled => (tr("Cancelled", "已取消"), theme::TEXT_2()),
                            };
                            mono(ui, name, color);
                            for value in [
                                record.tokens.map(|x| x.input),
                                record.tokens.map(|x| x.cache),
                                record.tokens.map(|x| x.output),
                            ] {
                                mono(
                                    ui,
                                    value.map_or_else(|| "—".into(), |n| n.to_string()),
                                    theme::TEXT(),
                                );
                            }
                            mono(
                                ui,
                                format!("{:.2} s", record.millis as f64 / 1000.0),
                                theme::TEXT_2(),
                            );
                            mono(ui, money(record.cost), theme::TEXT());
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(7.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(*page > 0, egui::Button::new(tr("Previous", "上一页")))
                .clicked()
            {
                *page -= 1;
            }
            mono(
                ui,
                format!("{} / {} · {}", *page + 1, count, analytics.requests.len()),
                theme::TEXT_2(),
            );
            if ui
                .add_enabled(*page + 1 < count, egui::Button::new(tr("Next", "下一页")))
                .clicked()
            {
                *page += 1;
            }
        });
    });
}

#[derive(Default)]
pub struct Editor {
    draft: Option<Provider>,
    setup: bool,
    secret: String,
    billing_secret: String,
    clear_billing_secret: bool,
    reveal: bool,
    calibrate: bool,
    delete: bool,
    pub error: Option<String>,
}

pub enum EditAction {
    Save(Provider),
    Activate(String),
    Delete(String),
    Sync(String),
    SyncModels(String),
}

impl Editor {
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn start_setup(&mut self, new_provider: bool) {
        self.close();
        self.setup = true;
        self.draft = new_provider.then(Provider::new);
    }

    pub fn setting_up(&self) -> bool {
        self.setup
    }

    pub fn editing_id(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.id.as_str())
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        providers: &Providers,
        ledger: &Ledger,
        busy: bool,
        billing_pending: impl Fn(&str) -> bool,
        sync_messages: &std::collections::HashMap<String, String>,
        models_pending: impl Fn(&str) -> bool,
        model_messages: &std::collections::HashMap<String, String>,
    ) -> Option<EditAction> {
        let mut action = None;
        ScrollArea::vertical().id_salt("providers_page").auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 28.0).clamp(160.0, 675.0);
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    ui.label(RichText::new(tr("API configuration", "API 配置")).size(29.0).strong());
                    note(ui, if self.setup {
                        tr("Enter the provider's Base URL, API key and model ID to connect.", "填写供应商的 Base URL、API 密钥与模型 ID 后即可连接。")
                    } else {
                        tr("Manage endpoints, available models and estimated costs.", "管理连接端点、可用模型与估算费用。")
                    });
                    ui.add_space(8.0);
                    card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            heading(ui, tr("Providers", "供应商列表"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::icon_text_button(ui, IconKind::Plus, tr("Add provider", "添加供应商")).clicked() {
                                    self.start_edit(Provider::new());
                                }
                            });
                        });
                        ui.separator();
                        if provider_row(ui, "CL", "Grok CLI", tr("Use the existing CLI configuration", "使用当前 CLI 配置"),
                            providers.active == CLI, !busy, false).1 {
                            action = Some(EditAction::Activate(CLI.to_owned()));
                        }
                        for provider in &providers.entries {
                            ui.separator();
                            let (edit, activate) = provider_row(ui, &provider.initials(), &provider.name, provider.backend.label(),
                                provider.id == providers.active, !busy && !provider.model.is_empty(), true);
                            if edit {
                                self.start_edit(provider.clone());
                            }
                            if activate { action = Some(EditAction::Activate(provider.id.clone())); }
                        }
                    });
                    ui.add_space(10.0);
                    if let Some(draft) = &mut self.draft {
                        let original = providers.entries.iter().find(|p| p.id == draft.id);
                        card(ui, |ui| {
                            heading(ui, if original.is_some() { tr("Edit provider", "编辑供应商") } else { tr("New provider", "新建供应商") });
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                field(ui, tr("Name", "名称"), &mut draft.name, 205.0, "xAI");
                                field(ui, tr("Badge", "徽标"), &mut draft.badge, 55.0, "XA");
                            });
                            ui.horizontal_wrapped(|ui| {
                                note(ui, tr("API format", "接口格式"));
                                egui::ComboBox::from_id_salt("provider_backend").selected_text(draft.backend.label()).show_ui(ui, |ui| {
                                    for backend in [Backend::Chat, Backend::Responses, Backend::Messages] {
                                        ui.selectable_value(&mut draft.backend, backend, backend.label());
                                    }
                                });
                            });
                            field(ui, "Base URL", &mut draft.base_url, (width - 34.0).max(90.0), "https://api.x.ai/v1");
                            note(ui, "API Key");
                            ui.horizontal_wrapped(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.secret).password(!self.reveal)
                                    .desired_width((width - 160.0).clamp(100.0, 300.0)).hint_text(
                                        if draft.has_key() { "••••••••••••" } else { "sk-…" }));
                                if widgets::ghost_button(ui, if self.reveal { tr("Hide", "隐藏") } else { tr("Show", "显示") }).clicked() {
                                    if !self.reveal && self.secret.is_empty() && draft.has_key() {
                                        match draft.key() {
                                            Ok(secret) => self.secret = secret,
                                            Err(err) => self.error = Some(err.to_string()),
                                        }
                                    }
                                    self.reveal = !self.reveal;
                                }
                            });
                            if !self.setup {
                                ui.separator();
                                heading(ui, tr("Balance and multiplier", "余额与消耗倍率"));
                                if let Some(original) = original {
                                    ui.horizontal_wrapped(|ui| {
                                        let pending = billing_pending(&original.id);
                                        let label = if pending { tr("Syncing…", "正在同步…") } else { tr("Sync from upstream", "从上游同步") };
                                        if ui.add_enabled_ui(!pending, |ui| widgets::icon_text_button(ui, IconKind::Refresh, label).clicked()).inner {
                                            action = Some(EditAction::Sync(original.id.clone()));
                                        }
                                        if let Some(snapshot) = &original.upstream {
                                            note(ui, format!("{} · {}", snapshot.source.label(), snapshot.fetched_at.with_timezone(&Local).format("%Y-%m-%d %H:%M")));
                                        }
                                    });
                                    if let Some(message) = sync_messages.get(&original.id) {
                                        note(ui, message);
                                    }
                                    if let Some(snapshot) = &original.upstream {
                                        ui.horizontal_wrapped(|ui| {
                                            if let Some(balance) = &snapshot.balance {
                                                let title = match balance.kind {
                                                    BalanceKind::Wallet => tr("Wallet balance", "账户余额"),
                                                    BalanceKind::Subscription => tr("Remaining subscription quota", "订阅剩余额度"),
                                                    BalanceKind::KeyQuota => tr("Remaining key quota", "Key 剩余额度"),
                                                    BalanceKind::UnlimitedKey => tr("Key quota", "Key 额度"),
                                                };
                                                note(ui, format!("{title} · {}", balance_label(Some(balance), None)));
                                                if let Some(limit) = balance.limit {
                                                    note(ui, format!("{} · {}", tr("Total quota", "总额度"), format_balance_amount(Some(limit), &balance.unit)));
                                                }
                                            }
                                            if let Some(rate) = snapshot.multiplier {
                                                note(ui, format!("{} · {rate:.2}x", tr("Upstream multiplier", "上游倍率")));
                                            } else {
                                                note(ui, tr("Using the manual multiplier", "当前采用手填倍率"));
                                            }
                                        });
                                        if snapshot.balance.as_ref().is_some_and(|b| b.kind == BalanceKind::UnlimitedKey) {
                                            let hint = if original.has_billing_token() {
                                                tr("The wallet balance is unavailable. Check the access token and user ID.", "上游未返回钱包余额，请检查账户访问令牌和用户 ID。")
                                            } else {
                                                tr("Save an account access token and user ID to sync the New API wallet.", "如需同步 New API 钱包，请填写账户访问令牌和用户 ID 后保存。")
                                            };
                                            note(ui, hint);
                                        }
                                    }
                                }
                                egui::CollapsingHeader::new(tr("Manual billing settings", "手动计费设置"))
                                    .id_salt(("manual_billing", &draft.id))
                                    .default_open(false)
                                    .show(ui, |ui| {
                                        if let Some(original) = original {
                                            let amount = usage::balance(
                                                original.balance, original.calibrated_at,
                                                &original.id, &ledger.requests,
                                            );
                                            ui.horizontal_wrapped(|ui| {
                                                note(ui, format!("{} {}", tr("Local estimate", "本地估算余额"), money(amount)));
                                                if widgets::ghost_button(ui, tr("Calibrate", "校准余额")).clicked() {
                                                    self.calibrate = true;
                                                    draft.balance = amount.map(|amount| amount.max(0.0));
                                                }
                                            });
                                        }
                                        ui.horizontal_wrapped(|ui| {
                                            if original.is_none() || self.calibrate {
                                                optional_amount(ui, tr("Balance $", "余额 $"), &mut draft.balance);
                                            }
                                            optional_amount(ui, tr("Quota $", "总额度 $"), &mut draft.quota);
                                            note(ui, tr("Fallback multiplier", "手填倍率"));
                                            ui.add(egui::DragValue::new(&mut draft.multiplier).range(0.0..=1_000.0).speed(0.05).fixed_decimals(2).suffix("x"));
                                        });
                                    });
                                ui.separator();
                                egui::CollapsingHeader::new(tr("New API account balance (optional)", "New API 账户余额（可选）"))
                                    .id_salt("billing_account").show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            field(ui, tr("User ID", "用户 ID"), &mut draft.billing_user, 90.0, "");
                                            ui.add(egui::TextEdit::singleline(&mut self.billing_secret).password(true)
                                                .desired_width(150.0).hint_text(if draft.has_billing_token() {
                                                    "••••••••••••"
                                                } else {
                                                    tr("Access token", "账户访问令牌")
                                                }));
                                            if draft.has_billing_token() {
                                                ui.checkbox(&mut self.clear_billing_secret, tr("Clear saved token", "清除已保存令牌"));
                                            }
                                        });
                                    });
                                ui.separator();
                            }
                            heading(ui, if self.setup {
                                tr("Models", "模型")
                            } else {
                                tr("Models and USD per 1M tokens", "模型与单价（美元／百万 Token）")
                            });
                            ui.checkbox(&mut draft.auto_models, tr("Automatically fetch available models", "自动从上游获取可用模型"));
                            if draft.auto_models {
                                note(ui, tr("Models are fetched after saving. Manual entries remain available.", "保存后从上游获取模型，手填模型仍可用。"));
                                if let Some(original) = original.filter(|p| p.auto_models) {
                                    let pending = models_pending(&original.id);
                                    let label = if pending { tr("Fetching models…", "正在获取模型…") } else { tr("Refresh models", "刷新模型") };
                                    if ui.add_enabled_ui(!pending, |ui| widgets::icon_text_button(ui, IconKind::Refresh, label).clicked()).inner {
                                        action = Some(EditAction::SyncModels(original.id.clone()));
                                    }
                                    if let Some(message) = model_messages.get(&original.id) {
                                        note(ui, message);
                                    } else if !original.discovered_models.is_empty() {
                                        note(ui, format!("{} {}", tr("Cached upstream models ·", "已缓存上游模型 ·"), original.discovered_models.len()));
                                    }
                                }
                            }
                            if !self.setup {
                                note(ui, tr("Supported Grok models use xAI list prices × the provider multiplier.", "已支持的 Grok 模型按 xAI 官方单价 × 供应商倍率估算。"));
                            }
                            let mut remove = None;
                            for (index, model) in draft.models.iter_mut().enumerate() {
                                ui.push_id(index, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        field(ui, tr("Model ID", "模型 ID"), &mut model.name, 190.0, "grok-4.6");
                                        let official = Rates::official_grok(&model.name, 0);
                                        if !self.setup && official.is_none() {
                                            let mut priced = model.rates.is_some();
                                            if ui.checkbox(&mut priced, tr("Set prices", "配置单价")).changed() {
                                                model.rates = priced.then(Rates::default);
                                            }
                                        }
                                        if widgets::icon_text_button(ui, IconKind::Trash, tr("Remove", "移除")).clicked() { remove = Some(index); }
                                    });
                                    if let Some(price) = Rates::official_grok(&model.name, 0).filter(|_| !self.setup) {
                                        note(ui, format!("{} · ${:.2} / ${:.2} / ${:.2}", tr("Official input / cache / output", "官方输入／缓存／输出"), price.input, price.cache, price.output));
                                    } else if let Some(price) = model.rates.as_mut().filter(|_| !self.setup) {
                                        ui.horizontal_wrapped(|ui| {
                                            rate(ui, tr("Input", "输入"), &mut price.input);
                                            rate(ui, tr("Cache read", "缓存读取"), &mut price.cache);
                                            rate(ui, tr("Output", "输出"), &mut price.output);
                                        });
                                    }
                                });
                            }
                            if let Some(index) = remove { draft.models.remove(index); }
                            if widgets::icon_text_button(ui, IconKind::Plus, tr("Add model", "添加模型")).clicked() {
                                draft.models.push(Model::default());
                            }
                            ui.separator();
                            if let Some(error) = &self.error { ui.colored_label(theme::DANGER(), error); }
                            if busy && draft.id == providers.active {
                                note(ui, tr("Wait for the active request before editing this provider.", "当前请求结束后可修改活跃供应商。"));
                            }
                            ui.horizontal_wrapped(|ui| {
                                let editable = !busy || draft.id != providers.active;
                                let save = if self.setup { tr("Save and connect", "保存并连接") } else { tr("Save provider", "保存供应商") };
                                if widgets::primary_button(ui, save, editable).clicked() {
                                    let mut candidate = draft.clone();
                                    if self.calibrate || original.is_none() { candidate.calibrated_at = chrono::Utc::now(); }
                                    let result = (|| {
                                        if !self.secret.trim().is_empty() { candidate.set_key(&self.secret)?; }
                                        candidate.billing_user = candidate.billing_user.trim().to_owned();
                                        candidate.validate()?;
                                        let changed_origin = original.is_some_and(|saved| {
                                            url::Url::parse(&saved.base_url).map(|url| url.origin()).ok()
                                                != url::Url::parse(&candidate.base_url).map(|url| url.origin()).ok()
                                        });
                                        if self.clear_billing_secret {
                                            candidate.set_billing_token("")?;
                                        } else if !self.billing_secret.trim().is_empty() {
                                            candidate.set_billing_token(&self.billing_secret)?;
                                        } else if changed_origin && candidate.has_billing_token() {
                                            candidate.set_billing_token("")?;
                                            candidate.billing_user.clear();
                                        }
                                        Ok::<_, anyhow::Error>(())
                                    })();
                                    match result {
                                        Ok(()) => action = Some(EditAction::Save(candidate)),
                                        Err(err) => self.error = Some(err.to_string()),
                                    }
                                }
                                if original.is_some() && editable &&
                                    widgets::ghost_text_button(ui, RichText::new(
                                        if self.delete { tr("Confirm deletion", "确认删除") } else { tr("Delete", "删除供应商") }
                                    ).color(theme::DANGER())).clicked() {
                                    if self.delete { action = Some(EditAction::Delete(draft.id.clone())); }
                                    else { self.delete = true; }
                                }
                            });
                        });
                    }
                    ui.add_space(26.0);
                });
            });
        });
        action
    }

    fn start_edit(&mut self, provider: Provider) {
        *self = Self { setup: self.setup, draft: Some(provider), ..Self::default() };
    }
}

fn provider_row(
    ui: &mut Ui,
    initials: &str,
    name: &str,
    hint: &str,
    active: bool,
    can_activate: bool,
    editable: bool,
) -> (bool, bool) {
    let mut edit = false;
    let mut activate = false;
    ui.horizontal_wrapped(|ui| {
        badge(ui, initials);
        ui.vertical(|ui| {
            ui.label(RichText::new(name).strong());
            note(ui, hint);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if active {
                ui.label(
                    RichText::new(tr("● Active", "● 当前使用"))
                        .color(theme::SUCCESS())
                        .size(11.0),
                );
            } else {
                activate = ui
                    .add_enabled_ui(can_activate, |ui| {
                        widgets::ghost_button(ui, tr("Activate", "设为当前"))
                    })
                    .inner
                    .clicked();
            }
            if editable {
                edit = widgets::ghost_button(ui, tr("Edit", "编辑")).clicked();
            }
        });
    });
    (edit, activate)
}

fn field(ui: &mut Ui, label: &str, text: &mut String, width: f32, hint: &str) {
    ui.vertical(|ui| {
        note(ui, label);
        ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(width.min(ui.available_width()))
                .hint_text(hint),
        );
    });
}

fn rate(ui: &mut Ui, label: &str, value: &mut f64) {
    note(ui, label);
    ui.add(
        egui::DragValue::new(value)
            .range(0.0..=1_000_000.0)
            .speed(0.05)
            .max_decimals(6)
            .prefix("$"),
    );
}

fn optional_amount(ui: &mut Ui, label: &str, amount: &mut Option<f64>) {
    let mut set = amount.is_some();
    if ui.checkbox(&mut set, label).changed() {
        *amount = set.then_some(0.0);
    }
    if let Some(value) = amount {
        ui.add(
            egui::DragValue::new(value)
                .range(0.0..=1_000_000_000.0)
                .speed(0.1)
                .fixed_decimals(2),
        );
    }
}
