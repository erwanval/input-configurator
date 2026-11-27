//! Small styling helpers: palette colours to iced colours, and the few box/button styles the mockup reuses.

use iced::widget::{button, container, svg, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, font};
use t0_core::{Palette, Rgba};

pub fn c(x: Rgba) -> Color {
    Color::from_rgba8(x.0, x.1, x.2, x.3 as f32 / 255.0)
}

pub fn hex(x: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", x.0, x.1, x.2)
}

pub const BOLD: Font = Font { weight: font::Weight::Semibold, ..Font::DEFAULT };
pub const MEDIUM: Font = Font { weight: font::Weight::Medium, ..Font::DEFAULT };

pub fn border(color: Rgba, width: f32, radius: f32) -> Border {
    Border { color: c(color), width, radius: radius.into() }
}

/// A box with a background and a 1 px border.
pub fn boxed(bg: Rgba, line: Rgba, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(c(bg))),
        border: border(line, 1.0, radius),
        ..container::Style::default()
    }
}

pub fn fill(bg: Rgba) -> container::Style {
    container::Style { background: Some(Background::Color(c(bg))), ..container::Style::default() }
}

/// A clickable box: background and border per state (normal, hovered, selected).
pub fn clickable(
    p: Palette,
    bg: Rgba,
    line: Rgba,
    sel: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, line) = if sel {
            (p.accent_soft, p.accent)
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            (bg, p.accent)
        } else {
            (bg, line)
        };
        button::Style {
            background: Some(Background::Color(c(bg))),
            text_color: c(p.text),
            border: border(line, 1.0, radius),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// A list row: transparent, panel2 on hover, accent-soft when selected.
pub fn row_item(p: Palette, sel: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, line) = if sel {
            (p.accent_soft, Rgba(p.accent.0, p.accent.1, p.accent.2, 90))
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            (p.panel2, Rgba(0, 0, 0, 0))
        } else {
            (Rgba(0, 0, 0, 0), Rgba(0, 0, 0, 0))
        };
        button::Style {
            background: Some(Background::Color(c(bg))),
            text_color: c(p.text),
            border: border(line, 1.0, 8.0),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// A plain text link (accent colour).
pub fn link(p: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: None,
        text_color: if status == button::Status::Hovered { c(p.text) } else { c(p.accent) },
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Primary (accent filled) button.
pub fn primary(p: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(if status == button::Status::Hovered {
            Color { a: 0.85, ..c(p.accent) }
        } else {
            c(p.accent)
        })),
        text_color: c(p.on_accent),
        border: border(p.accent, 1.0, 8.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn input(p: Palette, radius: f32) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| text_input::Style {
        background: Background::Color(c(p.bg)),
        border: border(if matches!(status, text_input::Status::Focused { .. }) { p.accent } else { p.line2 }, 1.0, radius),
        icon: c(p.faint),
        placeholder: c(p.faint),
        value: c(p.text),
        selection: c(p.accent_soft),
    }
}

pub fn glow(color: Rgba, alpha: f32, blur: f32) -> Shadow {
    Shadow { color: Color { a: alpha, ..c(color) }, offset: Vector::ZERO, blur_radius: blur }
}

/// A 24×24 stroked icon from one SVG path string, in the given colour.
pub fn icon(d: &str, color: Rgba, size: f32) -> svg::Svg<'static> {
    let doc = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{}" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="{d}"/></svg>"#,
        hex(color)
    );
    svg(svg::Handle::from_memory(doc.into_bytes())).width(size).height(size)
}

pub const LOGO: &str = "M5 3h4a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM15 13h4a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2h-4a2 2 0 0 1-2-2v-4a2 2 0 0 1 2-2zM15 7h4m0 0-2-2m2 2-2 2M9 17H5m0 0 2-2m-2 2 2 2";
pub const MOUSE: &str = "M12 3a6 6 0 0 1 6 6v6a6 6 0 0 1-12 0V9a6 6 0 0 1 6-6zM12 7v4";
pub const KEYBOARD: &str = "M4 6h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10";
pub const PAD: &str = "M7 7h10a5 5 0 0 1 4.8 6.4l-1 3.4a2.5 2.5 0 0 1-4.3.9L14.5 15h-5l-2 2.7a2.5 2.5 0 0 1-4.3-.9l-1-3.4A5 5 0 0 1 7 7zM8 10v3M6.5 11.5h3";
pub const TARGET: &str = "M4 12a8 8 0 1 0 16 0a8 8 0 1 0-16 0M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0M12 1v4M12 19v4M1 12h4M19 12h4";
pub const KBSM: &str = "M4 6h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM7 14h10";
