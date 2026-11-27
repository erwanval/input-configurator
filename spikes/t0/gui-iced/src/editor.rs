//! The button editor (right column): what it does, how it triggers.

use iced::widget::{Space, button, column, container, mouse_area, pick_list, row, scrollable, svg, text, text_input};
use iced::{Alignment, Background, Element, Length, Theme, mouse};
use t0_core::{ActionKind, App, Behaviour, Entry, Interval, Palette, keycaps};

use crate::style::{self, c, hex};
use crate::focus::Focus;
use crate::{Anim, Message};

fn section<'a>(p: Palette, title: &'a str) -> Element<'a, Message> {
    text(title.to_uppercase()).size(11).font(style::BOLD).color(c(p.faint)).into()
}

fn note<'a>(p: Palette, s: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(s).size(11.5).color(c(p.faint)).into()
}

pub fn view<'a>(app: &'a App, p: Palette, anim: Anim, focus: Option<Focus>) -> Element<'a, Message> {
    let dev = app.dev();
    let foot = container(text(format!("Changes apply instantly · preset “{}”", "Everyday")).size(11.5).color(c(p.faint)))
        .padding([10, 16])
        .width(Length::Fill)
        .style(move |_| container::Style { border: style::border(p.line, 0.0, 0.0), ..Default::default() });
    let body: Element<'a, Message> = match (app.selected.as_deref(), app.current_entry()) {
        (Some(id), Some(e)) => {
            let default = dev.input_default(id);
            let mut head = row![
                column![
                    text(dev.input_name(id)).size(15).font(style::BOLD).color(c(p.text)),
                    text(format!("Default: {default}")).size(12).color(c(p.muted)),
                ]
                .spacing(3)
                .width(Length::Fill)
            ];
            if e.is_changed() {
                head = head.push(button(text("Reset").size(13)).padding(0).style(style::link(p)).on_press(Message::Reset));
            }
            column![
                head,
                column![section(p, "What it does"), tiles(p, &e, dev.has_dpi, focus), detail(app, p, &e, &default, anim)].spacing(8),
                column![section(p, "How it triggers"), behaviours(p, &e, focus)].spacing(8),
            ]
            .spacing(18)
            .into()
        }
        _ => container(
            column![
                style::icon(style::TARGET, p.faint, 40.0),
                text("Pick a button").font(style::BOLD).color(c(p.text)),
                text("Click it on the drawing,\nor just press it on the device.").color(c(p.muted)).align_x(Alignment::Center),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding([40, 10])
        .center_x(Length::Fill)
        .into(),
    };
    container(
        column![
            scrollable(container(body).padding(16)).height(Length::Fill),
            iced::widget::rule::horizontal(1).style(move |_| iced::widget::rule::Style {
                color: c(p.line),
                radius: 0.0.into(),
                fill_mode: iced::widget::rule::FillMode::Full,
                snap: true
            }),
            foot
        ],
    )
    .width(350)
    .height(Length::Fill)
    .style(move |_| style::fill(p.panel))
    .into()
}

/// The action tiles shown for an entry (DPI only on devices with DPI).
pub fn tile_kinds(e: &Entry, has_dpi: bool) -> Vec<ActionKind> {
    ActionKind::ALL.into_iter().filter(|k| *k != ActionKind::Dpi || has_dpi || e.kind == ActionKind::Dpi).collect()
}

fn tiles<'a>(p: Palette, e: &Entry, has_dpi: bool, focus: Option<Focus>) -> Element<'a, Message> {
    let kinds = tile_kinds(e, has_dpi);
    let mut grid = column![].spacing(6);
    for chunk in kinds.chunks(4) {
        let mut r = row![].spacing(6);
        for &k in chunk {
            let on = e.kind == k;
            let col = if on { p.accent } else { p.muted };
            r = r.push(
                button(
                    column![style::icon(k.icon(), col, 18.0), text(k.label()).size(11.5).color(c(if on { p.text } else { p.muted }))]
                        .spacing(5)
                        .align_x(Alignment::Center)
                        .width(Length::Fill),
                )
                .padding([8, 4])
                .width(Length::Fill)
                .on_press(Message::Kind(k))
                .style(crate::focus::ring(p, focus == Some(Focus::Tile(k)), move |_, st| {
                    let mut s = style::clickable(p, p.panel2, p.line, on, 8.0)(&Theme::Dark, st);
                    if !on && st == button::Status::Hovered {
                        s.border.color = c(p.line2);
                    }
                    s
                })),
            );
        }
        for _ in chunk.len()..4 {
            r = r.push(Space::new().width(Length::Fill));
        }
        grid = grid.push(r);
    }
    grid.into()
}

fn detail<'a>(app: &'a App, p: Palette, e: &Entry, default: &str, anim: Anim) -> Element<'a, Message> {
    match e.kind {
        ActionKind::Default => text(format!("Does what it does out of the box: {default}.")).size(11.5).color(c(p.faint)).into(),
        ActionKind::Disable => note(p, "This button won't do anything."),
        ActionKind::Key => column![text("Key or shortcut").size(12).color(c(p.muted)), key_field(app, p, e.key.as_deref(), anim)].spacing(5).into(),
        _ => {
            let Some((label, opts, current)) = e.options() else { return Space::new().into() };
            let sel = opts.iter().find(|o| **o == current).copied();
            column![
                text(label).size(12).color(c(p.muted)),
                pick_list(opts, sel, |v: &str| Message::Opt(v.to_owned()))
                    .width(Length::Fill)
                    .padding([8, 9])
                    .text_size(13)
                    .style(move |_, st| pick_list::Style {
                        text_color: c(p.text),
                        placeholder_color: c(p.faint),
                        handle_color: c(p.muted),
                        background: Background::Color(c(p.bg)),
                        border: style::border(if st == pick_list::Status::Hovered { p.accent } else { p.line2 }, 1.0, 8.0),
                    })
                    .menu_style(move |_| iced::overlay::menu::Style {
                        background: Background::Color(c(p.panel2)),
                        border: style::border(p.line2, 1.0, 8.0),
                        text_color: c(p.text),
                        selected_text_color: c(p.text),
                        selected_background: Background::Color(c(p.accent_soft)),
                        shadow: style::glow(t0_core::Rgba(0, 0, 0, 255), 0.4, 20.0),
                    }),
            ]
            .spacing(5)
            .into()
        }
    }
}

fn keycap<'a>(p: Palette, k: &str) -> Element<'a, Message> {
    container(text(k.to_owned()).size(12).color(c(p.text)))
        .padding([1, 7])
        .style(move |_| container::Style {
            shadow: iced::Shadow { color: c(p.line2), offset: iced::Vector::new(0.0, 1.5), blur_radius: 0.0 },
            ..style::boxed(p.panel3, p.line2, 5.0)
        })
        .into()
}

fn keycap_row<'a>(p: Palette, parts: &[&str]) -> iced::widget::Row<'a, Message> {
    let mut r = row![].spacing(2).align_y(Alignment::Center);
    for (i, k) in parts.iter().enumerate() {
        if i > 0 {
            r = r.push(text(" + ").size(12).color(c(p.faint)));
        }
        r = r.push(keycap(p, k));
    }
    r
}

/// The key field: idle shows keycaps and "Change"; capturing turns red with a blinking dot and live modifiers.
pub fn key_field<'a>(app: &'a App, p: Palette, value: Option<&str>, anim: Anim) -> Element<'a, Message> {
    let capturing = app.capturing.as_ref();
    let on = capturing.is_some();
    let body: Element<'a, Message> = match capturing {
        Some(mods) => {
            let dot = container(Space::new().width(12).height(12)).style(move |_| container::Style {
                background: Some(Background::Color(iced::Color { a: anim.blink, ..c(p.rec) })),
                border: style::border(p.rec, 0.0, 6.0),
                shadow: style::glow(p.rec, 0.25 * anim.blink, 4.0),
                ..Default::default()
            });
            let inner: Element<'a, Message> = if mods.is_empty() {
                text("Press a key or shortcut now").color(c(p.rec_text)).into()
            } else {
                let parts: Vec<&str> = mods.iter().map(String::as_str).collect();
                keycap_row(p, &parts).push(text(" + …").color(c(p.faint))).into()
            };
            row![Space::new().width(2), dot, Space::new().width(4), inner].align_y(Alignment::Center).into()
        }
        None => match value {
            Some(v) => keycap_row(p, &keycaps(v)).into(),
            None => text("Not set").color(c(p.faint)).into(),
        },
    };
    let act = button(
        row![
            if on { text("✕").size(11.5).into() } else { Element::from(style::icon(style::KBSM, p.text, 13.0)) },
            text(if on { "Cancel" } else { "Change" }).size(11.5)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 8])
    .on_press(if on { Message::CancelCapture } else { Message::StartCapture })
    .style(move |_, st| button::Style {
        background: if on { None } else { Some(Background::Color(c(p.panel3))) },
        text_color: c(if on { p.rec_text } else { p.text }),
        border: style::border(
            if on { t0_core::Rgba(p.rec.0, p.rec.1, p.rec.2, 128) } else if st == button::Status::Hovered { p.accent } else { p.line2 },
            1.0,
            6.0,
        ),
        shadow: Default::default(),
        snap: true,
    });
    let field = mouse_area(
        container(row![container(body).width(Length::Fill).clip(true), act].align_y(Alignment::Center))
            .padding([5, 6])
            .height(40)
            .center_y(40)
            .style(move |_| {
                if on {
                    container::Style {
                        background: Some(Background::Color(c(p.rec_soft))),
                        border: style::border(p.rec, 2.0, 8.0),
                        shadow: style::glow(p.rec, 0.35 * anim.glow, 2.0 + 8.0 * anim.glow),
                        ..Default::default()
                    }
                } else {
                    style::boxed(p.bg, p.line2, 8.0)
                }
            }),
    )
    .on_press(if on { Message::Noop } else { Message::StartCapture })
    .interaction(mouse::Interaction::Pointer);
    let mut col = column![field].spacing(6);
    if on {
        col = col.push(
            text("Every key you press now is captured, including Esc. Hold modifiers first for a shortcut.")
                .size(11.5)
                .color(c(p.rec_text)),
        );
    }
    col.into()
}

fn timeline(p: Palette, b: Behaviour) -> svg::Svg<'static> {
    let (i, o) = b.timeline();
    let doc = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="112" height="34" viewBox="0 0 112 34" fill="none" stroke-width="1.4"><path d="{i}" stroke="{}"/><path d="{o}" stroke="{}"/></svg>"#,
        hex(p.faint),
        hex(p.accent)
    );
    svg(svg::Handle::from_memory(doc.into_bytes())).width(112).height(34)
}

fn behaviours<'a>(p: Palette, e: &Entry, focus: Option<Focus>) -> Element<'a, Message> {
    let m = e.kind == ActionKind::Macro;
    let normal_only = e.kind.normal_only();
    let mut col = column![].spacing(6);
    for b in Behaviour::ALL.into_iter().filter(|b| !m || b.for_macro()) {
        let on = e.behaviour == b;
        let dis = normal_only && b != Behaviour::Normal;
        let fade = |x: t0_core::Rgba| if dis { t0_core::Rgba(x.0, x.1, x.2, 90) } else { x };
        let card = row![
            column![
                text(b.label(m)).font(style::MEDIUM).color(c(fade(p.text))),
                text(b.description(m)).size(11.5).color(c(fade(p.muted)))
            ]
            .spacing(2)
            .width(Length::Fill),
            timeline(p, b).opacity(if dis { 0.35_f32 } else { 1.0 }),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        col = col.push(
            button(card)
                .padding([8, 10])
                .width(Length::Fill)
                .on_press_maybe((!dis).then_some(Message::Behaviour(b)))
                .style(crate::focus::ring(p, focus == Some(Focus::Beh(b)), move |_, st| {
                    let mut s = style::clickable(p, p.panel2, p.line, on, 9.0)(&Theme::Dark, st);
                    if dis {
                        s.background = Some(Background::Color(c(t0_core::Rgba(p.panel2.0, p.panel2.1, p.panel2.2, 110))));
                        s.border.color = c(t0_core::Rgba(p.line.0, p.line.1, p.line.2, 110));
                    } else if !on && st == button::Status::Hovered {
                        s.border.color = c(p.line2);
                    }
                    s
                })),
        );
    }
    if normal_only {
        col = col.push(note(p, "Only “Normal” makes sense for this action."));
    }
    if !normal_only && matches!(e.behaviour, Behaviour::Repeat | Behaviour::ToggleRepeat) {
        col = col.push(interval(p, e));
    }
    col.into()
}

fn radio_dot<'a>(p: Palette, on: bool) -> Element<'a, Message> {
    container(
        container(Space::new().width(7).height(7)).style(move |_| container::Style {
            background: on.then_some(Background::Color(c(p.accent))),
            border: style::border(p.accent, 0.0, 4.0),
            ..Default::default()
        }),
    )
    .width(15)
    .height(15)
    .center(15)
    .style(move |_| container::Style { border: style::border(if on { p.accent } else { p.line2 }, 1.5, 8.0), ..Default::default() })
    .into()
}

fn num<'a>(p: Palette, v: u32, f: fn(String) -> Message) -> Element<'a, Message> {
    text_input("", &v.to_string()).on_input(f).width(62).padding([4, 6]).align_x(iced::alignment::Horizontal::Right).style(move |t, s| {
        let mut st = style::input(p, 6.0)(t, s);
        st.background = Background::Color(c(p.panel2));
        st
    }).into()
}

fn interval<'a>(p: Palette, e: &Entry) -> Element<'a, Message> {
    let fixed = e.interval == Interval::Fixed;
    let opt = |on: bool, content: Element<'a, Message>, m: Message| -> Element<'a, Message> {
        mouse_area(row![radio_dot(p, on), content].spacing(8).align_y(Alignment::Center))
            .on_press(m)
            .interaction(mouse::Interaction::Pointer)
            .into()
    };
    container(
        column![
            text(if e.kind == ActionKind::Macro { "Pause between loops" } else { "Repeat every" }).size(12).color(c(p.muted)),
            opt(fixed, row![num(p, e.every_ms, Message::EveryMs), text("ms").color(c(p.muted))].spacing(6).align_y(Alignment::Center).into(), Message::Interval(Interval::Fixed)),
            opt(
                !fixed,
                row![
                    text("Random between").color(c(p.muted)),
                    num(p, e.min_ms, Message::MinMs),
                    text("and").color(c(p.muted)),
                    num(p, e.max_ms, Message::MaxMs),
                    text("ms").color(c(p.muted))
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
                Message::Interval(Interval::Random)
            ),
            text(e.rate_hint()).size(11).color(c(p.faint)),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .style(move |_| style::boxed(p.bg, p.line, 9.0))
    .into()
}
