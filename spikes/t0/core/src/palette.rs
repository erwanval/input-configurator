//! Colours of mockup v3 (dark) and a light variant derived from it. Both GUI builds use these,
//! so they look the same and only the toolkit differs.

/// RGBA, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

const fn hex(v: u32) -> Rgba {
    Rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}
const fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba(c.0, c.1, c.2, (a * 255.0) as u8)
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    pub panel: Rgba,
    pub panel2: Rgba,
    pub panel3: Rgba,
    pub line: Rgba,
    pub line2: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub faint: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    /// Text on an accent background.
    pub on_accent: Rgba,
    pub mapped: Rgba,
    pub mapped_soft: Rgba,
    pub rec: Rgba,
    pub rec_soft: Rgba,
    pub rec_text: Rgba,
    pub ok: Rgba,
    /// Device drawing.
    pub body_fill: Rgba,
    pub body_stroke: Rgba,
    pub well: Rgba,
    pub hs_fill: Rgba,
    pub hs_stroke: Rgba,
    pub hs_hover_fill: Rgba,
    pub hs_mapped_fill: Rgba,
    pub hs_sel_fill: Rgba,
    pub lead: Rgba,
    pub lead_mapped: Rgba,
    pub anchor_dot: Rgba,
    pub callout_sel_bg: Rgba,
}

pub const DARK: Palette = Palette {
    dark: true,
    bg: hex(0x14161b),
    panel: hex(0x1a1d24),
    panel2: hex(0x21252e),
    panel3: hex(0x2a2f3a),
    line: hex(0x2e3340),
    line2: hex(0x3a4050),
    text: hex(0xe7e9ef),
    muted: hex(0x99a0b0),
    faint: hex(0x687082),
    accent: hex(0x5b9dff),
    accent_soft: alpha(hex(0x5b9dff), 0.15),
    on_accent: hex(0x08111f),
    mapped: hex(0xf2b04a),
    mapped_soft: alpha(hex(0xf2b04a), 0.13),
    rec: hex(0xff5d5d),
    rec_soft: alpha(hex(0xff5d5d), 0.08),
    rec_text: hex(0xffc2c2),
    ok: hex(0x4fd18b),
    body_fill: hex(0x1f232c),
    body_stroke: hex(0x3b4252),
    well: hex(0x15181e),
    hs_fill: hex(0x262b35),
    hs_stroke: hex(0x465065),
    hs_hover_fill: hex(0x303848),
    hs_mapped_fill: hex(0x3a3222),
    hs_sel_fill: alpha(hex(0x5b9dff), 0.35),
    lead: hex(0x4a5163),
    lead_mapped: alpha(hex(0xf2b04a), 0.6),
    anchor_dot: hex(0x7c859a),
    callout_sel_bg: hex(0x1d2a44),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: hex(0xf4f5f8),
    panel: hex(0xffffff),
    panel2: hex(0xf0f2f6),
    panel3: hex(0xe3e7ee),
    line: hex(0xdde1e8),
    line2: hex(0xc9cfda),
    text: hex(0x1b1f27),
    muted: hex(0x5a6273),
    faint: hex(0x8a92a3),
    accent: hex(0x2f7cf6),
    accent_soft: alpha(hex(0x2f7cf6), 0.12),
    on_accent: hex(0xffffff),
    mapped: hex(0xb7740b),
    mapped_soft: alpha(hex(0xe59a1f), 0.14),
    rec: hex(0xe23c3c),
    rec_soft: alpha(hex(0xe23c3c), 0.07),
    rec_text: hex(0xb42828),
    ok: hex(0x1f9d5c),
    body_fill: hex(0xeef0f4),
    body_stroke: hex(0xb7bfcc),
    well: hex(0xdfe3ea),
    hs_fill: hex(0xffffff),
    hs_stroke: hex(0xa9b2c1),
    hs_hover_fill: hex(0xe8f0fe),
    hs_mapped_fill: hex(0xfbefd9),
    hs_sel_fill: alpha(hex(0x2f7cf6), 0.25),
    lead: hex(0xb3bac7),
    lead_mapped: alpha(hex(0xd08a17), 0.7),
    anchor_dot: hex(0x8a92a3),
    callout_sel_bg: hex(0xe6efff),
};
