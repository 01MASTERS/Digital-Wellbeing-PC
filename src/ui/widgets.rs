//! The handful of Mac-style controls the interface is built from.

use egui::*;

use super::theme::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Activity,
    Limits,
    Focus,
    Bedtime,
    Settings,
    Pause,
    Play,
    Minus,
    Left,
    Right,
    Search,
    Menu,
}

impl Icon {
    /// Draws the icon inside a square centred on `at`.
    pub fn paint(self, painter: &Painter, at: Pos2, size: f32, color: Color32) {
        let p = |x: f32, y: f32| at + vec2(x - 0.5, y - 0.5) * size;
        let stroke = Stroke::new((size * 0.095).max(1.3), color);
        let line = |points: &[(f32, f32)]| {
            painter.line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke);
        };
        let arc = |center: (f32, f32), radius: f32, from: f32, to: f32| {
            let steps = 28;
            let points = (0..=steps).map(|i| {
                let angle = (from + (to - from) * i as f32 / steps as f32).to_radians();
                p(center.0 + radius * angle.cos(), center.1 + radius * angle.sin())
            });
            painter.line(points.collect(), stroke);
        };
        match self {
            Self::Activity => {
                for (x, top) in [(0.2, 0.55), (0.5, 0.15), (0.8, 0.38)] {
                    let bar = Rect::from_min_max(p(x - 0.09, top), p(x + 0.09, 0.88));
                    painter.rect_filled(bar, size * 0.07, color);
                }
            }
            Self::Limits => {
                line(&[(0.22, 0.1), (0.78, 0.1)]);
                line(&[(0.22, 0.9), (0.78, 0.9)]);
                line(&[(0.29, 0.12), (0.31, 0.3), (0.5, 0.5), (0.69, 0.3), (0.71, 0.12)]);
                line(&[(0.29, 0.88), (0.31, 0.7), (0.5, 0.5), (0.69, 0.7), (0.71, 0.88)]);
            }
            Self::Focus => {
                arc((0.5, 0.5), 0.4, 0.0, 360.0);
                painter.circle_filled(at, size * 0.15, color);
            }
            Self::Bedtime => {
                let outer = (30..=30 + 250).step_by(10).map(|a| {
                    let a = (a as f32 - 10.0).to_radians();
                    p(0.47 + 0.4 * a.cos(), 0.53 + 0.4 * a.sin())
                });
                let mut points: Vec<Pos2> = outer.collect();
                let (tip, start) = (points[points.len() - 1], points[0]);
                let control = p(0.42, 0.62);
                points.extend((1..10).map(|i| {
                    let t = i as f32 / 10.0;
                    let (a, b) = (tip.lerp(control, t), control.lerp(start, t));
                    a.lerp(b, t)
                }));
                painter.add(Shape::closed_line(points, stroke));
            }
            Self::Settings => {
                for (y, knob) in [(0.24, 0.68), (0.5, 0.32), (0.76, 0.6)] {
                    line(&[(0.1, y), (0.9, y)]);
                    painter.circle_filled(p(knob, y), size * 0.12, color);
                }
            }
            Self::Pause => {
                for x in [0.34, 0.66] {
                    painter.rect_filled(Rect::from_min_max(p(x - 0.09, 0.2), p(x + 0.09, 0.8)), size * 0.05, color);
                }
            }
            Self::Play => {
                painter.add(Shape::convex_polygon(vec![p(0.3, 0.18), p(0.82, 0.5), p(0.3, 0.82)], color, Stroke::NONE));
            }
            Self::Minus => line(&[(0.2, 0.5), (0.8, 0.5)]),
            Self::Left => line(&[(0.62, 0.18), (0.34, 0.5), (0.62, 0.82)]),
            Self::Right => line(&[(0.38, 0.18), (0.66, 0.5), (0.38, 0.82)]),
            Self::Search => {
                arc((0.43, 0.43), 0.29, 0.0, 360.0);
                line(&[(0.65, 0.65), (0.88, 0.88)]);
            }
            Self::Menu => {
                line(&[(0.28, 0.38), (0.5, 0.14), (0.72, 0.38)]);
                line(&[(0.28, 0.62), (0.5, 0.86), (0.72, 0.62)]);
            }
        }
    }
}

/// Says what a custom-painted control is to screen readers, and shows keyboard focus.
fn describe(ui: &Ui, response: &Response, role: Role, selected: Option<bool>, label: &str, radius: f32) {
    let enabled = ui.is_enabled();
    response.widget_info(|| match selected {
        Some(on) => WidgetInfo::selected(role, enabled, on, label),
        None => WidgetInfo::labeled(role, enabled, label),
    });
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect.expand(2.0), radius + 2.0, Stroke::new(2.0, SUN), StrokeKind::Outside);
    }
}

/// One line of text in a fixed rectangle, cut with an ellipsis if it does not fit.
pub fn text_in(ui: &mut Ui, rect: Rect, align: Align, text: &str, font: FontId, color: Color32) {
    let layout = match align {
        Align::Max => Layout::right_to_left(Align::Center),
        Align::Center => Layout::centered_and_justified(Direction::LeftToRight),
        Align::Min => Layout::left_to_right(Align::Center),
    };
    let label = Label::new(RichText::new(text).font(font).color(color)).truncate();
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout)).add(label);
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).font(body(12.0)).color(INK_2)).wrap());
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Normal,
    Danger,
}

pub fn button(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), body(13.0), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 28.0), Sense::click());
    let (fill, hover, ink) = match tone {
        Tone::Primary => (SUN, Color32::from_rgb(0xff, 0xbc, 0x70), ON_SUN),
        Tone::Normal => (CONTROL, CONTROL_HOVER, INK),
        Tone::Danger => (CONTROL, CONTROL_HOVER, DANGER),
    };
    let fill = fill.lerp_to_gamma(hover, fade(ui, response.id.with("hover"), response.hovered()));
    let pressed = fade(ui, response.id.with("press"), response.is_pointer_button_down_on());
    ui.painter().rect_filled(rect.shrink(pressed), 7.0, fill.gamma_multiply(1.0 - 0.2 * pressed));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
    describe(ui, &response, Role::Button, None, text, 7.0);
    response
}

pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hovered = fade(ui, response.id.with("hover"), response.hovered());
    let pressed = fade(ui, response.id.with("press"), response.is_pointer_button_down_on());
    ui.painter().rect_filled(rect.shrink(pressed), 7.0, CONTROL.gamma_multiply(hovered));
    let color = if ui.is_enabled() { INK } else { INK_3.gamma_multiply(0.6) };
    icon.paint(ui.painter(), rect.center(), 13.0 - pressed, color);
    describe(ui, &response, Role::Button, None, label, 7.0);
    response.on_hover_text(label)
}

pub fn toggle(ui: &mut Ui, on: bool, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    let t = ui.ctx().animate_bool_responsive(response.id, on);
    ui.painter().rect_filled(rect, 11.0, RAISED.lerp_to_gamma(SUN, t));
    let x = lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 9.0, Color32::WHITE);
    describe(ui, &response, Role::Switch, Some(on), label, 11.0);
    response
}

/// A segmented control. Returns the segment that was clicked.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: Option<usize>) -> Option<usize> {
    let galleys: Vec<_> = options
        .iter()
        .map(|o| ui.painter().layout_no_wrap((*o).to_owned(), body(13.0), Color32::PLACEHOLDER))
        .collect();
    let width = galleys.iter().map(|g| g.size().x + 24.0).sum::<f32>() + 4.0;
    let (rect, base) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    ui.painter().rect_filled(rect, 7.0, CONTROL);
    let mut clicked = None;
    let mut x = rect.left() + 2.0;
    let segments: Vec<Rect> = (galleys.iter())
        .map(|galley| {
            let segment = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(galley.size().x + 24.0, 24.0));
            x = segment.right();
            segment
        })
        .collect();
    if let Some(target) = selected.map(|i| segments[i]) {
        // Relative to the control, so the thumb does not lag behind when the page scrolls.
        let left = glide(ui, (base.id, "left"), target.left() - rect.left());
        let right = glide(ui, (base.id, "right"), target.right() - rect.left());
        let thumb = target.with_min_x(rect.left() + left).with_max_x(rect.left() + right);
        ui.painter().rect_filled(thumb, 5.5, RAISED);
    }
    for (i, galley) in galleys.into_iter().enumerate() {
        let segment = segments[i];
        let response = ui.interact(segment, base.id.with(i), Sense::click());
        let on = selected == Some(i);
        let ink = INK_2.lerp_to_gamma(INK, fade(ui, response.id, on || response.hovered()));
        ui.painter().galley(segment.center() - galley.size() / 2.0, galley, ink);
        describe(ui, &response, Role::RadioButton, Some(on), options[i], 5.5);
        if response.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// A pop-up button. Returns the option that was picked.
pub fn choose<T: PartialEq + Copy>(ui: &mut Ui, id: &str, current: &str, options: &[(T, String)], selected: T) -> Option<T> {
    let mut picked = None;
    let response = ComboBox::from_id_salt(id)
        .selected_text(RichText::new(current).font(body(13.0)))
        .icon(|ui, rect, _, _| Icon::Menu.paint(ui.painter(), rect.center(), 11.0, INK_2))
        .show_ui(ui, |ui| {
            for (value, label) in options {
                if ui.selectable_label(*value == selected, label).clicked() {
                    picked = Some(*value);
                }
            }
        });
    response.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{id}: {current}")));
    picked
}

pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    ui.painter().rect_filled(rect, 7.0, CONTROL);
    Icon::Search.paint(ui.painter(), rect.left_center() + vec2(15.0, 0.0), 12.0, INK_2);
    let field = Rect::from_min_max(rect.min + vec2(28.0, 0.0), rect.max - vec2(6.0, 0.0));
    let edit = TextEdit::singleline(text)
        .hint_text(RichText::new(hint).color(INK_2))
        .frame(Frame::NONE)
        .margin(Margin::ZERO)
        .align(Align2::LEFT_CENTER)
        .font(body(13.0));
    ui.put(field, edit)
}

/// An inset group: the rounded box that holds related rows.
pub fn group<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::new().fill(GROUP).corner_radius(10).stroke(Stroke::new(1.0, LINE));
    frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            contents(ui)
        })
        .inner
}

pub fn hairline(ui: &mut Ui, inset: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.left() + inset..=rect.right(), rect.center().y, Stroke::new(1.0, LINE));
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(strong(13.0)));
}

/// A settings row: what it is on the left, its control on the right.
pub fn row<R>(ui: &mut Ui, title: &str, detail: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    let height = if detail.is_empty() { 44.0 } else { 56.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let inner = rect.shrink2(vec2(16.0, 0.0));
    let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    let result = control(&mut right);
    let text = inner.with_max_x(right.min_rect().left() - 12.0);
    if detail.is_empty() {
        text_in(ui, text, Align::Min, title, body(13.0), INK);
    } else {
        text_in(ui, Rect::from_min_size(text.min + vec2(0.0, 9.0), vec2(text.width(), 20.0)), Align::Min, title, body(13.0), INK);
        text_in(ui, Rect::from_min_size(text.min + vec2(0.0, 28.0), vec2(text.width(), 18.0)), Align::Min, detail, body(12.0), INK_2);
    }
    result
}

/// The logo as a gauge: the sun sinks as `level` goes from 1 to 0, and its reflection shortens.
pub fn sun(ui: &Ui, rect: Rect, level: f32, color: Color32) {
    let painter = ui.painter();
    let radius = rect.height() * 0.3;
    let horizon = rect.top() + radius * 2.0 + 2.0;
    let sky = Rect::from_min_max(rect.min, pos2(rect.right(), horizon));
    let center = pos2(rect.center().x, horizon + radius * (1.0 - 2.0 * level.clamp(0.0, 1.0)));
    painter.with_clip_rect(sky.intersect(painter.clip_rect())).circle_filled(center, radius, color);
    let thickness = rect.height() * 0.065;
    for (i, fade) in [1.0, 0.7, 0.42].into_iter().enumerate() {
        let width = radius * 2.0 * (1.0 - i as f32 * 0.32) * lerp(0.4..=1.0, level);
        let y = horizon + thickness * (1.3 + i as f32 * 1.9);
        let bar = Rect::from_center_size(pos2(rect.center().x, y), vec2(width, thickness));
        painter.rect_filled(bar, thickness / 2.0, color.gamma_multiply(fade));
    }
}
