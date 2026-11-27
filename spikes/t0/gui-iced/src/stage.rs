//! The device drawing: a canvas for the shapes and leader lines, with callout widgets pinned on top.

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Space, column, container, mouse_area, pin, responsive, row, stack, text};
use iced::{Element, Length, Point, Rectangle, Renderer, Theme, mouse};
use kurbo::PathEl;
use t0_core::{App, Drawing, Palette, Side};

use crate::Message;
use crate::style::{self, c};

/// The canvas part: body, hotspots, leader lines. Callouts are widgets (see `view`).
struct Shapes<'a> {
    drawing: &'a Drawing,
    p: Palette,
    hovered: Option<&'a str>,
    selected: Option<&'a str>,
    changed: Vec<bool>,
}

fn to_path(path: &kurbo::BezPath) -> Path {
    let pt = |p: kurbo::Point| Point::new(p.x as f32, p.y as f32);
    Path::new(|b| {
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => b.move_to(pt(p)),
                PathEl::LineTo(p) => b.line_to(pt(p)),
                PathEl::QuadTo(a, p) => b.quadratic_curve_to(pt(a), pt(p)),
                PathEl::CurveTo(a, bb, p) => b.bezier_curve_to(pt(a), pt(bb), pt(p)),
                PathEl::ClosePath => b.close(),
            }
        }
    })
}

/// Cursor position in drawing units, if over the canvas.
fn to_drawing(d: &Drawing, bounds: Rectangle, cursor: mouse::Cursor) -> Option<(f64, f64)> {
    let pos = cursor.position_in(bounds)?;
    let (s, ox, oy) = d.fit(bounds.width as f64, bounds.height as f64);
    Some(((pos.x as f64 - ox) / s, (pos.y as f64 - oy) / s))
}

impl canvas::Program<Message> for Shapes<'_> {
    /// The input id last reported as hovered, so a move only publishes on change.
    type State = Option<String>;

    fn update(
        &self,
        last: &mut Option<String>,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let hit = to_drawing(self.drawing, bounds, cursor)
            .and_then(|(x, y)| self.drawing.hit(x, y))
            .map(|i| self.drawing.hotspots[i].id.clone());
        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if hit.is_some() => {
                Some(canvas::Action::publish(Message::Select(hit)).and_capture())
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) if *last != hit => {
                *last = hit.clone();
                Some(canvas::Action::publish(Message::Hover(hit)))
            }
            _ => None,
        }
    }

    fn draw(&self, _: &Option<String>, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let p = self.p;
        let d = self.drawing;
        let mut f = Frame::new(renderer, bounds.size());
        let (s, ox, oy) = d.fit(bounds.width as f64, bounds.height as f64);
        f.translate(iced::Vector::new(ox as f32, oy as f32));
        f.scale(s as f32);
        for b in &d.body {
            let path = to_path(&b.path);
            if b.class == "well" {
                f.fill(&path, c(p.well));
            } else {
                f.fill(&path, c(p.body_fill));
                f.stroke(&path, Stroke::default().with_color(c(p.body_stroke)).with_width(1.5));
            }
        }
        for (i, h) in d.hotspots.iter().enumerate() {
            let sel = self.selected == Some(h.id.as_str());
            let changed = self.changed[i];
            let lead = if sel { p.accent } else if changed { p.lead_mapped } else { p.lead };
            let a = h.anchor;
            let l = h.lead_start();
            let line = Path::line(Point::new(l.x as f32, l.y as f32), Point::new(a.x as f32, a.y as f32));
            f.stroke(&line, Stroke::default().with_color(c(lead)).with_width(1.0));
            f.fill(&Path::circle(Point::new(a.x as f32, a.y as f32), 2.0), c(p.anchor_dot));
        }
        for (i, h) in d.hotspots.iter().enumerate() {
            let sel = self.selected == Some(h.id.as_str());
            let hov = self.hovered == Some(h.id.as_str());
            let changed = self.changed[i];
            let (fill, stroke, w) = if sel {
                (p.hs_sel_fill, p.accent, 2.0)
            } else if hov {
                (p.hs_hover_fill, p.accent, 1.2)
            } else if changed {
                (p.hs_mapped_fill, p.mapped, 1.2)
            } else {
                (p.hs_fill, p.hs_stroke, 1.2)
            };
            let path = to_path(&h.path);
            f.fill(&path, c(fill));
            f.stroke(&path, Stroke::default().with_color(c(stroke)).with_width(w));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &Option<String>, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match to_drawing(self.drawing, bounds, cursor).and_then(|(x, y)| self.drawing.hit(x, y)) {
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

const CALLOUT_H: f32 = 38.0;

/// One callout box: input name, action label (amber when changed), behaviour badge.
fn callout<'a>(app: &App, p: Palette, id: &str, name: &str) -> Element<'a, Message> {
    let (label, badge, changed) = app.callout(id);
    let sel = app.selected.as_deref() == Some(id);
    let hov = app.hovered.as_deref() == Some(id);
    let mut value = row![text(label).size(12).color(c(if changed { p.mapped } else { p.muted })).font(if changed {
        style::MEDIUM
    } else {
        iced::Font::DEFAULT
    })]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    if let Some(b) = badge {
        value = value.push(badge_view(p, b));
    }
    let bx = container(column![text(name.to_owned()).size(10.5).color(c(p.faint)), value])
        .padding([3, 8])
        .height(CALLOUT_H)
        .max_width(200)
        .clip(true)
        .center_y(CALLOUT_H)
        .style(move |_| {
            let line = if sel || hov {
                p.accent
            } else if changed {
                alpha(p.mapped, 140)
            } else {
                p.line2
            };
            style::boxed(if sel { p.callout_sel_bg } else { p.panel }, line, 7.0)
        });
    mouse_area(bx)
        .on_press(Message::Select(Some(id.to_owned())))
        .on_enter(Message::Hover(Some(id.to_owned())))
        .on_exit(Message::Hover(None))
        .interaction(mouse::Interaction::Pointer)
        .into()
}

fn alpha(x: t0_core::Rgba, a: u8) -> t0_core::Rgba {
    t0_core::Rgba(x.0, x.1, x.2, a)
}

pub fn badge_view<'a>(p: Palette, b: &str) -> Element<'a, Message> {
    container(text(b.to_owned()).size(10).color(c(p.text)))
        .padding([0, 5])
        .style(move |_| style::boxed(p.panel3, p.panel3, 4.0))
        .into()
}

/// The stage for a device with a drawing: canvas plus pinned callouts, scaled to the space available.
pub fn view<'a>(app: &'a App, p: Palette, drawing: &'a Drawing) -> Element<'a, Message> {
    responsive(move |size| {
        let (s, ox, oy) = drawing.fit(size.width as f64, size.height as f64);
        let changed = drawing.hotspots.iter().map(|h| app.entry(app.dev().id, &h.id).is_changed()).collect();
        let shapes = canvas::Canvas::new(Shapes {
            drawing,
            p,
            hovered: app.hovered.as_deref(),
            selected: app.selected.as_deref(),
            changed,
        })
        .width(Length::Fill)
        .height(Length::Fill);
        let mut layers: Vec<Element<'a, Message>> = vec![shapes.into()];
        for h in &drawing.hotspots {
            let x = (ox + h.label.x * s) as f32;
            let y = (oy + h.label.y * s) as f32 - CALLOUT_H / 2.0;
            let co = callout(app, p, &h.id, &h.name);
            let placed: Element<'a, Message> = match h.side {
                Side::Right => pin(co).x(x).y(y).into(),
                Side::Left => pin(container(co).width(x.max(0.0)).align_right(x.max(0.0))).y(y).into(),
                Side::Center => pin(container(co).width((2.0 * x).max(0.0)).center_x((2.0 * x).max(0.0))).y(y).into(),
            };
            layers.push(placed);
        }
        stack(layers).width(Length::Fill).height(Length::Fill).into()
    })
    .into()
}

/// The stage for a device without a drawing: a "press a button" box and a 2-column list of inputs.
pub fn generic<'a>(app: &'a App, p: Palette) -> Element<'a, Message> {
    let dev = app.dev();
    let big = container(
        column![
            style::icon(style::TARGET, p.faint, 40.0),
            text("No drawing for this device yet").size(15).font(style::BOLD).color(c(p.text)),
            text("Press any button on it, or pick one below.").color(c(p.muted)),
        ]
        .spacing(6)
        .align_x(iced::Alignment::Center),
    )
    .padding(26)
    .center_x(Length::Fill)
    .style(move |_| style::boxed(alpha(p.bg, 0), p.line2, 14.0));
    let items: Vec<Element<'a, Message>> = dev
        .inputs()
        .into_iter()
        .map(|(id, name, _)| {
            let (label, badge, changed) = app.callout(&id);
            let sel = app.selected.as_deref() == Some(id.as_str());
            let mut v = row![text(label).color(c(if changed { p.mapped } else { p.muted }))].spacing(4);
            if let Some(b) = badge {
                v = v.push(badge_view(p, b));
            }
            iced::widget::button(column![text(name).size(11).color(c(p.faint)), v])
                .padding([8, 10])
                .width(Length::Fill)
                .on_press(Message::Select(Some(id)))
                .style(style::clickable(p, if sel { p.callout_sel_bg } else { p.panel }, if changed { p.mapped } else { p.line2 }, sel, 8.0))
                .into()
        })
        .collect();
    let mut rows = column![].spacing(8);
    let mut it = items.into_iter();
    while let Some(a) = it.next() {
        let b = it.next().unwrap_or_else(|| Space::new().width(Length::Fill).into());
        rows = rows.push(row![a, b].spacing(8));
    }
    container(column![big, rows].spacing(16).max_width(520)).center_x(Length::Fill).into()
}
