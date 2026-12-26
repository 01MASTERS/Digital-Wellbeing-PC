//! Stacked bars of time by category, and a ring of shares.

use egui::*;

use super::format::short;
use super::theme::{self, *};
use crate::model::Category;

pub type Stack = [f64; 7];

pub struct Bars<'a> {
    pub columns: &'a [Stack],
    /// Name of a column in tooltips and for screen readers, and its axis label (empty to skip).
    pub names: &'a dyn Fn(usize) -> (String, String),
    pub selected: Option<usize>,
    /// Top of the scale in seconds; picked from the data if `None`.
    pub scale: Option<f64>,
    /// A dashed reference line.
    pub target: Option<f64>,
    /// Columns drawn on a tinted background.
    pub shaded: &'a dyn Fn(usize) -> bool,
    pub clickable: bool,
    /// 0 to 1 while the page opens: how far the bars have risen.
    pub rise: f32,
}

const AXIS: f32 = 34.0;
const LABELS: f32 = 20.0;

impl Bars<'_> {
    /// Returns the column that was clicked.
    pub fn show(&self, ui: &mut Ui, size: Vec2) -> Option<usize> {
        let (rect, base) = ui.allocate_exact_size(size, Sense::hover());
        let plot = Rect::from_min_max(rect.min, rect.max - vec2(AXIS, LABELS));
        let highest = self.columns.iter().map(|c| c.iter().sum()).fold(self.target.unwrap_or(0.0), f64::max);
        let scale = self.scale.unwrap_or_else(|| {
            let hours = [0.5, 1.0, 2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0];
            hours.into_iter().map(|h| h * 3600.0).find(|s| *s >= highest).unwrap_or(32.0 * 3600.0)
        });
        let height = |seconds: f64| (seconds / scale) as f32 * plot.height();
        let slot = plot.width() / self.columns.len() as f32;
        let slot_rect = |i: usize| Rect::from_min_size(plot.min + vec2(slot * i as f32, 0.0), vec2(slot, plot.height()));

        for i in (0..self.columns.len()).filter(|i| (self.shaded)(*i)) {
            ui.painter().rect_filled(slot_rect(i), 0.0, Color32::from_white_alpha(7));
        }
        for part in [0.0, 0.5, 1.0] {
            let y = ui.painter().round_to_pixel_center(plot.bottom() - part as f32 * plot.height());
            ui.painter().hline(plot.x_range(), y, Stroke::new(1.0, LINE));
            if part > 0.0 {
                let label = short(scale * part);
                ui.painter().text(pos2(plot.right() + 7.0, y), Align2::LEFT_CENTER, label, body(11.0), INK_3);
            }
        }

        let mut clicked = None;
        for (i, stack) in self.columns.iter().enumerate() {
            let area = slot_rect(i);
            let (name, label) = (self.names)(i);
            let total: f64 = stack.iter().sum();
            let sense = if self.clickable { Sense::click() } else { Sense::hover() };
            let response = ui.interact(area.expand2(vec2(0.0, LABELS)), base.id.with(i), sense);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name}, {}", short(total))));

            let faded = fade(ui, response.id, self.selected.is_some_and(|s| s != i) && !response.hovered());
            let width = (slot * 0.62).min(24.0);
            let mut bottom = plot.bottom();
            // Bars grow and shrink into the next day's rather than jumping.
            let heights: [f32; 7] =
                std::array::from_fn(|part| glide(ui, (base.id, i, part), height(stack[part])) * self.rise);
            let top_part = heights.iter().rposition(|h| *h >= 0.5);
            for (part, full) in heights.into_iter().enumerate().filter(|(_, h)| *h >= 0.5) {
                let full = full.min(bottom - plot.top());
                let gap = if Some(part) != top_part && full > 3.0 { 1.5 } else { 0.0 };
                let bar = Rect::from_min_max(
                    pos2(area.center().x - width / 2.0, bottom - full + gap),
                    pos2(area.center().x + width / 2.0, bottom),
                );
                let round = if Some(part) == top_part { (width / 4.0).min(4.0).min(full) as u8 } else { 0 };
                let color = theme::category(Category::ALL[part]).gamma_multiply(1.0 - 0.55 * faded);
                ui.painter().rect_filled(bar, CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, color);
                bottom -= full;
            }
            if !label.is_empty() {
                let on = self.selected == Some(i);
                let (font, ink) = if on { (strong(11.5), INK) } else { (body(11.5), INK_2) };
                // "Mon" shrinks to "M" when the columns of a week get narrow.
                let label = if self.columns.len() == 7 && slot < 34.0 { label[..1].to_owned() } else { label };
                ui.painter().text(pos2(area.center().x, plot.bottom() + 12.0), Align2::CENTER_CENTER, label, font, ink);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(area, 4.0, Stroke::new(2.0, SUN), StrokeKind::Inside);
            }
            if response.clicked() {
                clicked = Some(i);
            }
            response.on_hover_ui_at_pointer(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(format!("{name}   {}", short(total))).font(strong(12.0)));
                for (part, seconds) in stack.iter().enumerate().filter(|(_, s)| **s >= 30.0) {
                    legend_entry(ui, Category::ALL[part], *seconds);
                }
            });
        }

        if let Some(target) = self.target.filter(|t| *t <= scale) {
            let y = ui.painter().round_to_pixel_center(plot.bottom() - height(target));
            let ends = [pos2(plot.left(), y), pos2(plot.right(), y)];
            ui.painter().extend(Shape::dashed_line(&ends, Stroke::new(1.5, INK_2), 6.0, 4.0));
        }
        clicked
    }
}

/// Shares of a whole, clockwise from the top.
pub struct Ring<'a> {
    /// Seconds and colour of each.
    pub parts: &'a [(f64, Color32)],
    /// 0 to 1 while the page opens: how far round the ring has been drawn.
    pub rise: f32,
}

impl Ring<'_> {
    const THICKNESS: f32 = 14.0;

    /// The part of a ring in `rect` that the pointer is over.
    pub fn hovered(&self, ui: &Ui, rect: Rect) -> Option<usize> {
        let from_center = ui.input(|i| i.pointer.hover_pos()).filter(|_| ui.rect_contains_pointer(rect))? - rect.center();
        let outside = from_center.length() - rect.width() / 2.0;
        if !(-Self::THICKNESS - 4.0..=2.0).contains(&outside) {
            return None;
        }
        let mut left = f64::from(from_center.x.atan2(-from_center.y).to_degrees().rem_euclid(360.0));
        let total: f64 = self.parts.iter().map(|p| p.0).sum();
        self.parts.iter().position(|(seconds, _)| {
            left -= seconds / total * 360.0;
            left < 0.0
        })
    }

    pub fn show(&self, ui: &Ui, rect: Rect, highlighted: Option<usize>) {
        let radius = (rect.width() - Self::THICKNESS) / 2.0;
        let total: f64 = self.parts.iter().map(|p| p.0).sum();
        // In degrees from the top.
        let arc = |start: f32, length: f32, color| {
            let steps = (length / 3.0).ceil();
            let point = |step: usize| {
                let angle = (start + length * step as f32 / steps - 90.0).to_radians();
                rect.center() + radius * Vec2::angled(angle)
            };
            ui.painter().line((0..=steps as usize).map(point).collect(), Stroke::new(Self::THICKNESS, color));
        };
        if total <= 0.0 {
            arc(0.0, 360.0, CONTROL);
        }
        let gap = if self.parts.len() == 1 { 0.0 } else { (2.5 / radius).to_degrees() };
        let mut from = 0.0;
        for (part, (seconds, color)) in self.parts.iter().enumerate() {
            let share = if total > 0.0 { (seconds / total) as f32 } else { 0.0 };
            // One day turns into the next.
            let sweep = glide(ui, ("ring", part), share * 360.0) * self.rise;
            let faded = fade(ui, ui.scope_id().with(("ring", part)), highlighted.is_some_and(|h| h != part));
            if sweep > 0.3 {
                let color = color.gamma_multiply(1.0 - 0.7 * faded);
                // Even the smallest part keeps a visible sliver.
                arc(from + gap / 2.0, (sweep - gap).max(1.2), color);
            }
            from += sweep;
        }
    }
}

pub fn legend_entry(ui: &mut Ui, category: Category, seconds: f64) {
    // One allocation, so that a wrapping layout moves the entry to the next line as a whole.
    let name = ui.painter().layout_no_wrap(category.name().to_owned(), body(12.0), INK_2);
    let time = ui.painter().layout_no_wrap(short(seconds), body(12.0), INK);
    let (name_width, height) = (name.size().x, name.size().y);
    let (rect, response) = ui.allocate_exact_size(vec2(21.0 + name_width + time.size().x, height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{} {}", category.name(), short(seconds))));
    let swatch = Rect::from_center_size(rect.left_center() + vec2(4.5, 0.0), Vec2::splat(9.0));
    ui.painter().rect_filled(swatch, 2.5, theme::category(category));
    ui.painter().galley(rect.min + vec2(15.0, 0.0), name, INK_2);
    ui.painter().galley(rect.min + vec2(21.0 + name_width, 0.0), time, INK);
}
