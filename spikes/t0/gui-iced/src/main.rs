//! Spike T0: the Devices tab and button editor of mockup v3, in iced.

mod editor;
mod focus;
mod profiles;
mod settings;
mod stage;
mod style;

use std::time::{Duration, Instant};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Space, button, column, container, mouse_area, opaque, row, scrollable, stack, text, text_input};
use iced::{Alignment, Background, Element, Length, Subscription, Task, Theme, mouse};
use t0_core::{ActionKind, App, Behaviour, DeviceKind, Interval, Palette, ProfileSort, Rgba, ThemeChoice};

use style::c;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Devices,
    Macros,
    Profiles,
    Settings,
}

#[derive(Clone, Debug)]
pub enum Message {
    Tab(Tab),
    ToggleMenu,
    CloseMenu,
    MenuFilter(String),
    PickProfile(u32),
    ToggleRemap,
    Undo,
    Theme(ThemeChoice),
    SystemDark(bool),
    SelectDevice(usize),
    Hover(Option<String>),
    Select(Option<String>),
    Kind(ActionKind),
    Opt(String),
    StartCapture,
    CancelCapture,
    Key(keyboard::Event),
    Behaviour(Behaviour),
    Interval(Interval),
    EveryMs(String),
    MinMs(String),
    MaxMs(String),
    Reset,
    Tick,
    ProfileFilter(String),
    Sort(ProfileSort),
    SelectProfile(u32),
    DragStart(usize, u32),
    DragOver(usize, bool),
    MouseReleased,
    ChooseFolder,
    FolderChosen(Option<String>),
    Shot(iced::window::Screenshot),
    Settings(settings::Msg),
    /// Keyboard navigation (focus.rs).
    Nav(focus::Nav),
    Noop,
}

/// A profile drag in progress: custom-order index of the dragged row, and the visible row under the
/// cursor with whether the cursor is in its lower half.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub from: usize,
    pub over: Option<(usize, bool)>,
}

/// Animation values derived from the clock (pulsing dots, blinking capture dot, glow).
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    pub blink: f32,
    pub glow: f32,
    pub pulse: f32,
}

struct Gui {
    app: App,
    tab: Tab,
    system_dark: Option<bool>,
    menu_open: bool,
    menu_filter: String,
    drag: Option<Drag>,
    toast_at: Option<Instant>,
    start: Instant,
    now: Instant,
    picking: bool,
    inst: settings::State,
    /// Keyboard focus kept by the app (iced has none for buttons).
    focus: Option<focus::Focus>,
    /// True while a Nav activation runs, so it doesn't clear the focus like a mouse click does.
    nav_active: bool,
    /// Screenshot mode (T0_SHOT_OUT): ticks left before the app captures itself and exits.
    shot_in: Option<u32>,
}

impl Gui {
    fn new() -> (Self, Task<Message>) {
        let now = Instant::now();
        let inst = settings::State::load();
        let tab = if inst.first_run() { Tab::Settings } else { Tab::Devices };
        let inst_auto = settings::State { installed: inst.installed.clone(), from_install: inst.from_install, payload: inst.payload.clone(), ..Default::default() };
        (
            Gui {
                app: App::new(),
                tab,
                system_dark: None,
                menu_open: false,
                menu_filter: String::new(),
                drag: None,
                toast_at: None,
                start: now,
                now,
                picking: false,
                inst,
                focus: None,
                nav_active: false,

                shot_in: std::env::var_os("T0_SHOT_OUT").map(|_| 30),
            }
            .demo(std::env::var("T0_SHOT").ok().as_deref())
            .nav_hook(),
            if std::env::var("T0_SHOT").as_deref() == Ok("picker") {
                Task::done(Message::ChooseFolder)
            } else if let Some(m) = settings::auto(&inst_auto) {
                Task::done(Message::Settings(m))
            } else {
                Task::none()
            },
        )
    }

    /// Test hook (agents can't press keys): T0_NAV=tab,down,activate,… applied before the first frame,
    /// which is the only frame a hidden test window is sure to get.
    fn nav_hook(mut self) -> Self {
        if let Ok(seq) = std::env::var("T0_NAV") {
            for n in seq.split(',').filter_map(focus::parse_nav) {
                let _ = self.nav(n);
            }
        }
        self
    }

    /// Screenshot states (agents can't click): T0_SHOT=edit|capture|light|generic|profiles|drag.
    fn demo(mut self, shot: Option<&str>) -> Self {
        let a = &mut self.app;
        match shot {
            Some("edit") => {
                a.select_input(Some("dpiup".into()));
                a.edit(|e| e.behaviour = Behaviour::ToggleRepeat);
                a.hovered = Some("wclick".into());
            }
            Some("capture") => {
                a.select_input(Some("left".into()));
                a.edit(|e| e.kind = ActionKind::Key);
                a.capturing = Some(vec!["Ctrl".into(), "Shift".into()]);
            }
            Some("light") => {
                a.theme = ThemeChoice::Light;
                a.select_input(Some("wclick".into()));
            }
            Some("xbox") => {
                a.select_device(1);
                a.select_input(Some("X".into()));
            }
            Some("generic") => {
                a.select_device(2);
                a.select_input(Some("b4".into()));
            }
            Some("profiles") => self.tab = Tab::Profiles,
            Some("drag") => {
                self.tab = Tab::Profiles;
                a.selected_profile = Some(1);
                self.drag = Some(Drag { from: 0, over: Some((3, true)) });
            }
            Some("menu") => self.menu_open = true,
            Some("picker") => self.tab = Tab::Profiles,
            _ => {}
        }
        self
    }

    fn palette(&self) -> Palette {
        let dark = match self.app.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => self.system_dark.unwrap_or(true),
        };
        if dark { t0_core::DARK } else { t0_core::LIGHT }
    }

    fn anim(&self) -> Anim {
        let t = (self.now - self.start).as_secs_f32();
        let blink = 0.25 + 0.75 * (0.5 + 0.5 * (t * std::f32::consts::TAU).cos());
        let glow = 0.5 - 0.5 * (t * std::f32::consts::TAU / 1.4).cos();
        let pulse = (t % 1.8) / 1.8;
        Anim { blink, glow, pulse }
    }

    fn toast(&mut self) {
        self.toast_at = Some(Instant::now());
    }

    fn update(&mut self, m: Message) -> Task<Message> {
        // A mouse click on a focusable item hides the keyboard focus ring (focus-visible).
        if !self.nav_active
            && matches!(m, Message::SelectDevice(_) | Message::Kind(_) | Message::Behaviour(_) | Message::SelectProfile(_) | Message::DragStart(..) | Message::Select(_))
        {
            self.focus = None;
        }
        let a = &mut self.app;
        match m {
            Message::Tab(t) => {
                self.tab = t;
                self.menu_open = false;
                a.capturing = None;
            }
            Message::ToggleMenu => {
                self.menu_open = !self.menu_open;
                self.menu_filter.clear();
                if self.menu_open {
                    return iced::widget::operation::focus("menu-filter");
                }
            }
            Message::CloseMenu => self.menu_open = false,
            Message::MenuFilter(s) => self.menu_filter = s,
            Message::PickProfile(id) => {
                a.active_profile = id;
                self.menu_open = false;
            }
            Message::ToggleRemap => a.remapping = !a.remapping,
            Message::Undo => {
                a.undo();
                self.toast();
            }
            Message::Theme(t) => a.theme = t,
            Message::SystemDark(d) => self.system_dark = Some(d),
            Message::SelectDevice(i) => a.select_device(i),
            Message::Hover(h) => a.hovered = h,
            Message::Select(id) => a.select_input(id),
            Message::Kind(k) => a.edit(|e| e.kind = k),
            Message::Opt(v) => a.edit(|e| e.set_option(&v)),
            Message::StartCapture => a.capturing = Some(Vec::new()),
            Message::CancelCapture => a.capturing = None,
            Message::Nav(n) => return self.nav(n),
            Message::Key(ev) if a.capturing.is_none() => {
                if let Some(n) = focus::nav_of(ev) {
                    return self.nav(n);
                }
            }
            Message::Key(ev) => match ev {
                keyboard::Event::KeyPressed { key, physical_key, repeat: false, .. } => {
                    if let Some((name, is_mod)) = key_name(&key, physical_key) {
                        a.capture_key(&name, is_mod);
                    }
                }
                keyboard::Event::KeyReleased { key, physical_key, .. } => {
                    if let Some((name, true)) = key_name(&key, physical_key) {
                        a.capture_release(&name);
                    }
                }
                _ => {}
            },
            Message::Behaviour(b) => a.edit(|e| e.behaviour = b),
            Message::Interval(i) => a.edit(|e| e.interval = i),
            Message::EveryMs(s) => a.edit(|e| e.every_ms = parse_ms(&s, e.every_ms)),
            Message::MinMs(s) => a.edit(|e| e.min_ms = parse_ms(&s, e.min_ms)),
            Message::MaxMs(s) => a.edit(|e| e.max_ms = parse_ms(&s, e.max_ms)),
            Message::Reset => {
                a.reset_selected();
                self.toast();
            }
            Message::Tick => {
                self.now = Instant::now();
                if let Some(n) = self.shot_in.as_mut() {
                    *n -= 1;
                    if *n == 0 {
                        return iced::window::latest().and_then(iced::window::screenshot).map(Message::Shot);
                    }
                }
                if self.toast_at.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) {
                    self.toast_at = None;
                    self.app.toast = None;
                }
            }
            Message::ProfileFilter(s) => a.profile_filter = s,
            Message::Sort(s) => a.profile_sort = s,
            Message::SelectProfile(id) => a.selected_profile = Some(id),
            Message::DragStart(from, id) => {
                a.selected_profile = Some(id);
                self.drag = Some(Drag { from, over: None });
            }
            Message::DragOver(vi, after) => {
                if let Some(d) = self.drag.as_mut() {
                    d.over = Some((vi, after));
                }
            }
            Message::MouseReleased => {
                if let Some(d) = self.drag.take()
                    && let Some(slot) = profiles::drop_slot(&d)
                {
                    let vis: Vec<usize> = a.visible_profiles().iter().map(|(ci, _)| *ci).collect();
                    let to = vis.get(slot).copied().unwrap_or_else(|| vis.last().map_or(0, |l| l + 1));
                    a.move_profile(d.from, to);
                }
            }
            Message::ChooseFolder => {
                self.picking = true;
                return Task::perform(pick_folder(), Message::FolderChosen);
            }
            Message::FolderChosen(f) => {
                self.picking = false;
                if f.is_some() {
                    a.export_folder = f;
                }
            }
            Message::Shot(img) => {
                let out = std::env::var("T0_SHOT_OUT").unwrap_or_default();
                let file = std::fs::File::create(&out).expect("screenshot file");
                let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.size.width, img.size.height);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().and_then(|mut w| w.write_image_data(&img.rgba)).expect("png");
                return iced::exit();
            }
            Message::Settings(m) => return settings::update(&mut self.inst, m),
            Message::Noop => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![Subscription::run(system_theme)];
        // Animations: pulsing dots (Devices tab), the blinking capture dot and the toast timeout.
        if self.tab == Tab::Devices || self.toast_at.is_some() || self.shot_in.is_some() {
            subs.push(iced::time::every(Duration::from_millis(50)).map(|_| Message::Tick));
        }
        // Capture keys while the key field listens, navigation keys otherwise.
        subs.push(keyboard::listen().map(Message::Key));
        if self.drag.is_some() {
            subs.push(iced::event::listen_with(|e, _, _| match e {
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::MouseReleased),
                _ => None,
            }));
        }
        Subscription::batch(subs)
    }

    fn view(&self) -> Element<'_, Message> {
        let p = self.palette();
        let main: Element<'_, Message> = match self.tab {
            Tab::Devices => row![self.devices_side(p), self.center(p), editor::view(&self.app, p, self.anim(), self.focus)].into(),
            Tab::Profiles => row![profiles::side(&self.app, p, self.drag.as_ref(), self.focus), profiles::main_area(&self.app, p, self.picking)].into(),
            Tab::Settings => settings::view(&self.inst, p),
            Tab::Macros => container(text("Not part of the T0 spike.").color(c(p.muted))).center(Length::Fill).into(),
        };
        let page = column![self.top(p), hline(p), container(main).height(Length::Fill), hline(p), self.status(p)];
        let mut layers: Vec<Element<'_, Message>> = vec![container(page).style(move |_| style::fill(p.bg)).into()];
        if self.app.toast.is_some() || self.toast_at.is_some() {
            let msg = self.app.toast.clone().unwrap_or_default();
            let t = container(
                row![
                    text(msg).color(c(p.text)),
                    button(text("Undo")).padding(0).style(style::link(p)).on_press_maybe((!self.app.undo.is_empty()).then_some(Message::Undo))
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            )
            .padding([8, 14])
            .style(move |_| iced::widget::container::Style {
                shadow: style::glow(Rgba(0, 0, 0, 255), 0.4, 30.0),
                ..style::boxed(if p.dark { Rgba(0x2b, 0x31, 0x40, 255) } else { p.panel }, p.line2, 9.0)
            });
            layers.push(container(opaque(t)).align_bottom(Length::Fill).center_x(Length::Fill).padding(iced::Padding { bottom: 44.0, ..Default::default() }).into());
        }
        if self.menu_open {
            layers.push(mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(Message::CloseMenu).into());
            layers.push(
                container(opaque(self.profile_menu(p)))
                    .align_right(Length::Fill)
                    .padding(iced::Padding { top: 44.0, right: TOP_RIGHT_WIDTH, ..Default::default() })
                    .into(),
            );
        }
        stack(layers).into()
    }

    fn top(&self, p: Palette) -> Element<'_, Message> {
        let a = &self.app;
        let tabs = [("Devices", Tab::Devices), ("Macros", Tab::Macros), ("Profiles", Tab::Profiles), ("Settings", Tab::Settings)];
        let mut tabrow = row![].spacing(2);
        for (label, t) in tabs {
            let on = self.tab == t;
            tabrow = tabrow.push(
                button(text(label).font(style::MEDIUM).color(c(if on { p.text } else { p.muted })))
                    .padding([7, 12])
                    .on_press(Message::Tab(t))
                    .style(move |_, st| button::Style {
                        background: if on {
                            Some(Background::Color(c(p.panel3)))
                        } else if st == button::Status::Hovered {
                            Some(Background::Color(c(p.panel2)))
                        } else {
                            None
                        },
                        border: style::border(p.panel3, 0.0, 7.0),
                        ..Default::default()
                    }),
            );
        }
        let profile_btn = button(
            row![text("Profile").color(c(p.muted)), text(a.active_profile_name().to_owned()).font(style::BOLD), text("▾").color(c(p.faint))]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .on_press(Message::ToggleMenu)
        .style(style::clickable(p, p.panel2, p.line2, false, 8.0));
        let switch = mouse_area(
            row![
                container(
                    container(Space::new().width(14).height(14)).style(move |_| container::Style {
                        background: Some(Background::Color(if a.remapping { iced::Color::WHITE } else { c(Rgba(0xcf, 0xd3, 0xdc, 255)) })),
                        border: style::border(p.line2, 0.0, 7.0),
                        ..Default::default()
                    })
                )
                .padding(3)
                .width(34)
                .height(20)
                .align_x(if a.remapping { iced::alignment::Horizontal::Right } else { iced::alignment::Horizontal::Left })
                .style(move |_| style::boxed(if a.remapping { p.accent } else { p.panel3 }, p.panel3, 10.0)),
                text(if a.remapping { "Remapping on" } else { "Remapping paused" }).color(c(if a.remapping { p.text } else { p.muted })),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .on_press(Message::ToggleRemap)
        .interaction(mouse::Interaction::Pointer);
        let undo = button(text("↶ Undo").color(c(if a.undo.is_empty() { p.faint } else { p.text })))
            .padding([6, 10])
            .on_press_maybe((!a.undo.is_empty()).then_some(Message::Undo))
            .style(style::clickable(p, Rgba(0, 0, 0, 0), p.line2, false, 8.0));
        let theme = profiles::seg(p, &[("System", ThemeChoice::System), ("Light", ThemeChoice::Light), ("Dark", ThemeChoice::Dark)], a.theme, Message::Theme, true);
        container(
            row![
                style::icon(style::LOGO, p.accent, 20.0),
                text("Input Configurator").font(style::BOLD),
                Space::new().width(8),
                tabrow,
                Space::new().width(Length::Fill),
                profile_btn,
                container(row![switch, undo, theme].spacing(14).align_y(Alignment::Center)).width(TOP_RIGHT_WIDTH - 14.0).align_right(Length::Shrink),
            ]
            .spacing(14)
            .align_y(Alignment::Center),
        )
        .padding([0, 14])
        .height(48)
        .center_y(48)
        .style(move |_| style::fill(p.panel))
        .into()
    }

    fn profile_menu(&self, p: Palette) -> Element<'_, Message> {
        let q = self.menu_filter.to_lowercase();
        let mut list = column![].spacing(0);
        for prof in self.app.profiles.iter().filter(|x| x.name.to_lowercase().contains(&q)) {
            let on = prof.id == self.app.active_profile;
            list = list.push(
                button(row![text(if on { "✓" } else { "" }).color(c(p.accent)).width(14), text(prof.name.clone())].spacing(8))
                    .width(Length::Fill)
                    .padding([7, 9])
                    .on_press(Message::PickProfile(prof.id))
                    .style(menu_item(p)),
            );
        }
        container(
            column![
                text_input("Find a profile…", &self.menu_filter)
                    .id("menu-filter")
                    .on_input(Message::MenuFilter)
                    .padding([6, 9])
                    .size(12.5)
                    .style(style::input(p, 7.0)),
                scrollable(list).height(Length::Shrink).height(260),
                hline(p),
                button(row![text("⚙").color(c(p.accent)).width(14), text("Manage profiles…")].spacing(8))
                    .width(Length::Fill)
                    .padding([7, 9])
                    .on_press(Message::Tab(Tab::Profiles))
                    .style(menu_item(p)),
            ]
            .spacing(6),
        )
        .padding(6)
        .width(270)
        .style(move |_| container::Style {
            shadow: style::glow(Rgba(0, 0, 0, 255), 0.4, 30.0),
            ..style::boxed(p.panel2, p.line2, 10.0)
        })
        .into()
    }

    /// Focus order of the current screen: device list, action tiles, behaviour cards; or the profile rows.
    fn focus_order(&self) -> Vec<focus::Focus> {
        use focus::Focus;
        let a = &self.app;
        match self.tab {
            Tab::Devices => {
                let mut v: Vec<Focus> = (0..a.devices.len()).map(Focus::Device).collect();
                if let Some(e) = a.current_entry() {
                    v.extend(editor::tile_kinds(&e, a.dev().has_dpi).into_iter().map(Focus::Tile));
                    let m = e.kind == ActionKind::Macro;
                    v.extend(Behaviour::ALL.into_iter().filter(|b| (!m || b.for_macro()) && (!e.kind.normal_only() || *b == Behaviour::Normal)).map(Focus::Beh));
                }
                v
            }
            Tab::Profiles => a.visible_profiles().into_iter().map(|(_, p)| Focus::Profile(p.id)).collect(),
            _ => Vec::new(),
        }
    }

    fn nav(&mut self, n: focus::Nav) -> Task<Message> {
        use focus::{Focus, Nav};
        let order = self.focus_order();
        // Keep the focus valid when the screen changed under it.
        if self.focus.is_some_and(|f| !order.contains(&f)) {
            self.focus = None;
        }
        if n == Nav::Activate {
            let Some(f) = self.focus else { return Task::none() };
            let m = match f {
                Focus::Device(i) => Message::SelectDevice(i),
                Focus::Tile(k) => Message::Kind(k),
                Focus::Beh(b) => Message::Behaviour(b),
                Focus::Profile(id) => Message::SelectProfile(id),
            };
            self.nav_active = true;
            let t = self.update(m);
            self.nav_active = false;
            return t;
        }
        self.focus = focus::step(&order, self.focus, n, 4);
        if matches!(n, Nav::Next | Nav::Prev) {
            // Tab leaves a focused text input (iced's own focus) for ours.
            return iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus());
        }
        Task::none()
    }

    fn devices_side(&self, p: Palette) -> Element<'_, Message> {
        let a = &self.app;
        let mut col = column![text("DEVICES").size(11).font(style::BOLD).color(c(p.faint))].spacing(4);
        for (i, d) in a.devices.iter().enumerate() {
            let sel = i == a.device;
            let n = a.changed_count(d.id);
            let ic = match d.kind {
                DeviceKind::Mouse => style::MOUSE,
                DeviceKind::Keyboard => style::KEYBOARD,
                DeviceKind::Controller => style::PAD,
            };
            let mut sub = row![text("Everyday").size(11.5).color(c(p.muted))];
            if n > 0 {
                sub = sub.push(text(format!(" · {n} changed")).size(11.5).color(c(p.mapped)));
            }
            col = col.push(
                button(
                    row![
                        container(style::icon(ic, if sel { p.accent } else { p.muted }, 18.0))
                            .center(34)
                            .style(move |_| style::boxed(p.panel3, p.panel3, 8.0)),
                        column![text(d.name).font(style::MEDIUM), sub].spacing(2),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([9, 8])
                .on_press(Message::SelectDevice(i))
                .style(focus::ring(p, self.focus == Some(focus::Focus::Device(i)), style::row_item(p, sel))),
            );
        }
        col = col.push(Space::new().height(Length::Fill));
        col = col.push(
            container(
                text("Plug a device in and it shows up here. Devices without a drawing still work: press their buttons to configure them.")
                    .size(11.5)
                    .color(c(p.faint)),
            )
            .padding(8),
        );
        container(col).padding([12, 8]).width(220).height(Length::Fill).style(move |_| style::fill(p.panel)).into()
    }

    fn center(&self, p: Palette) -> Element<'_, Message> {
        let a = &self.app;
        let d = a.dev();
        let header = row![
            column![
                text(d.name).size(17).font(style::BOLD),
                row![
                    text(format!("{} · ", d.connection)).size(12).color(c(p.muted)),
                    text(d.usb_id).size(12).font(iced::Font::MONOSPACE).color(c(p.muted)),
                    text(" · ").size(12).color(c(p.muted)),
                    text("connected").size(12).color(c(p.ok)),
                ]
            ]
            .spacing(3)
            .width(Length::Fill),
            button(row![text("Preset").color(c(p.muted)), text("Everyday").font(style::BOLD), text("▾").color(c(p.faint))].spacing(8))
                .padding([6, 10])
                .style(style::clickable(p, p.panel2, p.line2, false, 8.0)),
        ]
        .align_y(Alignment::Center);
        let capturing = a.capturing.is_some();
        let anim = self.anim();
        let dot_color = if capturing { p.rec } else { p.ok };
        let ring = 7.0 * anim.pulse;
        let dot = container(Space::new().width(8).height(8)).style(move |_| container::Style {
            background: Some(Background::Color(c(dot_color))),
            border: style::border(dot_color, 0.0, 4.0),
            shadow: iced::Shadow { color: iced::Color { a: 0.55 * (1.0 - anim.pulse), ..c(dot_color) }, offset: iced::Vector::ZERO, blur_radius: ring },
            ..Default::default()
        });
        let listen = container(
            row![
                dot,
                text(if capturing {
                    "Key capture on: device buttons are not being selected"
                } else {
                    "Press a button on the device to select it"
                })
                .size(12)
                .color(c(if capturing { p.rec_text } else { p.muted }))
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([5, 10])
        .style(move |_| {
            if capturing {
                style::boxed(p.rec_soft, Rgba(p.rec.0, p.rec.1, p.rec.2, 140), 8.0)
            } else {
                container::Style { border: style::border(p.line2, 1.0, 8.0), ..style::fill(p.panel) }
            }
        });
        let stage: Element<'_, Message> = match &d.drawing {
            Some(dr) => stage::view(a, p, dr),
            None => stage::generic(a, p),
        };
        column![
            container(header).padding(iced::Padding { top: 14.0, right: 18.0, bottom: 10.0, left: 18.0 }),
            container(row![Space::new().width(Length::Fill), listen]).padding(iced::Padding { top: 0.0, right: 18.0, bottom: 10.0, left: 18.0 }),
            container(stage).padding(iced::Padding { top: 10.0, right: 18.0, bottom: 16.0, left: 18.0 }).width(Length::Fill).height(Length::Fill).center(Length::Fill),
        ]
        .width(Length::Fill)
        .into()
    }

    fn status(&self, p: Palette) -> Element<'_, Message> {
        let cap = |k: &'static str| -> Element<'_, Message> {
            container(text(k).size(10.5).color(c(p.text))).padding([0, 5]).style(move |_| style::boxed(p.panel3, p.line2, 4.0)).into()
        };
        container(
            row![
                text("● Service running").size(11.5).color(c(p.ok)),
                text("4 devices").size(11.5).color(c(p.faint)),
                Space::new().width(Length::Fill),
                text("Emergency stop: hold").size(11.5).color(c(p.faint)),
                cap("Ctrl"),
                cap("Alt"),
                cap("Backspace"),
                text("for 2 s").size(11.5).color(c(p.faint)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([0, 14])
        .height(30)
        .center_y(30)
        .style(move |_| style::fill(p.panel))
        .into()
    }
}

/// Width reserved right of the profile button (switch, undo, theme selector), so the profile menu can be
/// anchored under the button: iced has no anchored popup widget besides pick_list/combo_box.
const TOP_RIGHT_WIDTH: f32 = 420.0;

fn hline<'a>(p: Palette) -> Element<'a, Message> {
    container(Space::new().height(1).width(Length::Fill)).style(move |_| style::fill(p.line)).into()
}

fn menu_item(p: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, st| button::Style {
        background: (st == button::Status::Hovered).then_some(Background::Color(c(p.panel3))),
        text_color: c(p.text),
        border: style::border(p.panel3, 0.0, 6.0),
        ..Default::default()
    }
}

fn parse_ms(s: &str, old: u32) -> u32 {
    if s.is_empty() {
        return 0;
    }
    s.parse::<u32>().map(|v| v.min(60_000)).unwrap_or(old)
}

/// Display name of a key for the capture field, and whether it is a modifier. Uses the layout's key
/// (keysym), so an AZERTY "A" shows as "A". The real app reads physical keys from the service instead.
fn key_name(key: &Key, _phys: keyboard::key::Physical) -> Option<(String, bool)> {
    Some(match key {
        Key::Named(n) => match n {
            Named::Control => ("Ctrl".into(), true),
            Named::Shift => ("Shift".into(), true),
            Named::Alt | Named::AltGraph => ("Alt".into(), true),
            Named::Super | Named::Meta => ("Super".into(), true),
            Named::Space => ("Space".into(), false),
            Named::Escape => ("Esc".into(), false),
            Named::Enter => ("Enter".into(), false),
            Named::Backspace => ("Backspace".into(), false),
            Named::Tab => ("Tab".into(), false),
            Named::ArrowUp => ("↑".into(), false),
            Named::ArrowDown => ("↓".into(), false),
            Named::ArrowLeft => ("←".into(), false),
            Named::ArrowRight => ("→".into(), false),
            other => (format!("{other:?}"), false),
        },
        Key::Character(s) => (s.to_uppercase(), false),
        Key::Unidentified => return None,
    })
}

/// Follows the desktop's colour scheme through the settings portal, live.
fn system_theme() -> impl iced::futures::Stream<Item = Message> {
    use ashpd::desktop::settings::{ColorScheme, Settings};
    use iced::futures::{SinkExt, StreamExt};
    iced::stream::channel(4, async |mut out: iced::futures::channel::mpsc::Sender<Message>| {
        let Ok(s) = Settings::new().await else { return };
        if let Ok(cs) = s.color_scheme().await {
            let _ = out.send(Message::SystemDark(cs != ColorScheme::PreferLight)).await;
        }
        if let Ok(mut changes) = s.receive_color_scheme_changed().await {
            while let Some(cs) = changes.next().await {
                let _ = out.send(Message::SystemDark(cs != ColorScheme::PreferLight)).await;
            }
        }
        std::future::pending::<()>().await;
    })
}

/// Opens the desktop's folder picker through xdg-desktop-portal.
async fn pick_folder() -> Option<String> {
    use ashpd::desktop::file_chooser::SelectedFiles;
    let files = SelectedFiles::open_file()
        .title("Choose an export folder")
        .directory(true)
        .modal(true)
        .send()
        .await
        .ok()?
        .response()
        .ok()?;
    let uri = files.uris().first()?.as_str().to_owned();
    Some(percent_decode(uri.strip_prefix("file://").unwrap_or(&uri)))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn main() -> iced::Result {
    iced::application(Gui::new, Gui::update, Gui::view)
        .title("Input Configurator (iced spike)")
        .subscription(Gui::subscription)
        .theme(|g: &Gui| if g.palette().dark { Theme::Dark } else { Theme::Light })
        .window(iced::window::Settings {
            size: iced::Size::new(1320.0, 780.0),
            min_size: Some(iced::Size::new(1100.0, 640.0)),
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "input-configurator".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .default_font(iced::Font::DEFAULT)
        .settings(iced::Settings { default_text_size: 13.0.into(), antialiasing: true, ..Default::default() })
        .run()
}
