//! Profiles tab: filterable list with drag-to-reorder, and an export card with the portal folder picker.

use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text, text_input};
use iced::{Alignment, Background, Element, Length, mouse};
use t0_core::{App, Palette, ProfileSort, Rgba};

use crate::style::{self, c};
use crate::focus::Focus;
use crate::{Drag, Message};

const ROW_H: f32 = 30.0;

/// The drop slot (index in the visible list, 0..=len) currently under the dragged row.
pub fn drop_slot(drag: &Drag) -> Option<usize> {
    drag.over.map(|(i, after)| i + after as usize)
}

pub fn seg<'a, T: Copy + PartialEq + 'a>(p: Palette, items: &[(&'a str, T)], cur: T, f: fn(T) -> Message, small: bool) -> Element<'a, Message> {
    let mut r = row![].spacing(0);
    for &(label, v) in items {
        let on = v == cur;
        r = r.push(
            button(text(label).size(if small { 11.5 } else { 13.0 }).color(c(if on { p.text } else { p.muted })))
                .padding(if small { [2, 8] } else { [5, 11] })
                .on_press(f(v))
                .style(move |_, _| button::Style {
                    background: on.then_some(Background::Color(c(p.panel3))),
                    border: style::border(p.panel3, 0.0, 6.0),
                    ..Default::default()
                }),
        );
    }
    container(r).padding(2).style(move |_| style::boxed(p.panel2, p.line, 8.0)).into()
}

pub fn side<'a>(app: &'a App, p: Palette, drag: Option<&Drag>, focus: Option<Focus>) -> Element<'a, Message> {
    let custom = app.profile_sort == ProfileSort::Custom;
    let visible = app.visible_profiles();
    let slot = drag.and_then(drop_slot);
    let mut list = column![].spacing(0);
    let line = |on: bool| -> Element<'a, Message> {
        container(Space::new().height(2).width(Length::Fill))
            .style(move |_| if on { style::fill(p.accent) } else { container::Style::default() })
            .into()
    };
    for (vi, (ci, prof)) in visible.iter().enumerate() {
        list = list.push(line(slot == Some(vi)));
        let sel = app.selected_profile == Some(prof.id);
        let dragged = drag.is_some_and(|d| d.from == *ci);
        let fg = if dragged { p.faint } else { p.text };
        let mut r = row![].spacing(6).align_y(Alignment::Center);
        if custom {
            r = r.push(text("⋮⋮").size(11).color(c(p.faint)));
        }
        r = r.push(text(prof.name.clone()).color(c(fg)).width(Length::Fill).wrapping(text::Wrapping::None));
        if prof.id == app.active_profile {
            r = r.push(container(Space::new().width(7).height(7)).style(move |_| container::Style {
                background: Some(Background::Color(c(p.ok))),
                border: style::border(p.ok, 0.0, 4.0),
                ..Default::default()
            }));
        }
        let bg = if dragged {
            p.panel2
        } else if sel {
            p.accent_soft
        } else {
            Rgba(0, 0, 0, 0)
        };
        let focused = focus == Some(Focus::Profile(prof.id));
        let item = container(r).padding([0, 8]).height(ROW_H).center_y(ROW_H).width(Length::Fill).style(move |_| {
            let mut s = style::boxed(bg, if sel && !dragged { Rgba(p.accent.0, p.accent.1, p.accent.2, 90) } else { Rgba(0, 0, 0, 0) }, 7.0);
            if focused {
                s.border.color = c(p.accent);
                s.border.width = 2.0;
            }
            s
        });
        let (vi, ci, id) = (vi, *ci, prof.id);
        let mut area = mouse_area(item).on_press(if custom { Message::DragStart(ci, id) } else { Message::SelectProfile(id) });
        if custom {
            area = area
                .on_move(move |pt| Message::DragOver(vi, pt.y > ROW_H / 2.0))
                .interaction(if drag.is_some() { mouse::Interaction::Grabbing } else { mouse::Interaction::Grab });
        } else {
            area = area.interaction(mouse::Interaction::Pointer);
        }
        list = list.push(area);
    }
    list = list.push(line(slot == Some(visible.len())));
    let head = row![
        text(format!("PROFILES · {}", app.profiles.len())).size(11).font(style::BOLD).color(c(p.faint)).width(Length::Fill),
        button(text("+ New").size(12)).padding([4, 9]).style(style::clickable(p, p.panel3, p.line2, false, 7.0)),
    ]
    .align_y(Alignment::Center);
    let filter = text_input("Filter…", &app.profile_filter)
        .on_input(Message::ProfileFilter)
        .padding([6, 9])
        .size(12.5)
        .style(style::input(p, 7.0));
    let sortbar = row![
        text("Order").size(11.5).color(c(p.faint)),
        seg(p, &[("A–Z", ProfileSort::Alpha), ("Custom", ProfileSort::Custom)], app.profile_sort, Message::Sort, true)
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    container(
        column![
            container(head).padding([4, 8]),
            container(filter).padding([0, 4]),
            container(sortbar).padding([2, 6]),
            scrollable(list).height(Length::Fill),
            container(button(text("↓ Import…").size(12)).padding(0).style(style::link(p))).padding(8),
        ]
        .spacing(6),
    )
    .padding([12, 8])
    .width(220)
    .height(Length::Fill)
    .style(move |_| style::fill(p.panel))
    .into()
}

pub fn main_area<'a>(app: &'a App, p: Palette, picking: bool) -> Element<'a, Message> {
    let name = app
        .selected_profile
        .and_then(|id| app.profiles.iter().find(|x| x.id == id))
        .map(|x| x.name.clone())
        .unwrap_or_else(|| "No profile selected".into());
    let active = app.selected_profile == Some(app.active_profile);
    let mut head = row![text(name).size(17).font(style::BOLD).color(c(p.text))].spacing(10).align_y(Alignment::Center);
    if active {
        head = head.push(
            container(text("Active").size(11).font(style::BOLD).color(c(p.ok)))
                .padding([2, 8])
                .style(move |_| style::boxed(Rgba(p.ok.0, p.ok.1, p.ok.2, 36), Rgba(0, 0, 0, 0), 5.0)),
        );
    }
    let folder = app.export_folder.clone().unwrap_or_default();
    let export = container(
        column![
            text("Export this profile").size(14).font(style::BOLD).color(c(p.text)),
            text("Saves the profile with its presets and macros to a .icx file you can share.").size(12.5).color(c(p.muted)),
            row![
                text("Folder").color(c(p.muted)).width(70),
                text_input("No folder chosen", &folder).padding([7, 9]).style(style::input(p, 7.0)),
                button(text(if picking { "Choosing…" } else { "Choose…" }))
                    .padding([7, 11])
                    .on_press_maybe((!picking).then_some(Message::ChooseFolder))
                    .style(style::clickable(p, p.panel3, p.line2, false, 8.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![Space::new().width(Length::Fill), button(text("Export").font(style::BOLD)).padding([7, 11]).style(style::primary(p))],
        ]
        .spacing(10),
    )
    .padding([14, 16])
    .style(move |_| style::boxed(p.panel, p.line, 10.0));
    let explain = container(
        text("A profile picks one preset per device. Drag ⋮⋮ in Custom order to change the order used by “Next profile” and the tray menu.")
            .size(12.5)
            .color(c(p.muted)),
    )
    .padding([12, 14])
    .width(Length::Fill)
    .style(move |_| style::boxed(p.panel, p.line, 10.0));
    column![
        container(head).padding([12, 18]).width(Length::Fill),
        iced::widget::rule::horizontal(1).style(move |_| iced::widget::rule::Style {
            color: c(p.line),
            radius: 0.0.into(),
            fill_mode: iced::widget::rule::FillMode::Full,
            snap: true
        }),
        container(column![explain, export].spacing(14).max_width(720)).padding([14, 18]),
    ]
    .width(Length::Fill)
    .into()
}
