//! Device drawings (ADR 0018): restricted SVG with the geometry only. Names and defaults come from
//! the definition. Only the GUI needs this module (cargo feature `drawings`).
//!
//! Every shape becomes an SVG path string (`d`, for Slint's `Path`) and a `kurbo::BezPath` (for
//! hit-testing), as in spike T0.

use std::collections::BTreeSet;

use ic_codes::{Code, InputId};
use kurbo::{BezPath, Circle, Ellipse, Point, RoundedRect, Shape as _};

use crate::Definition;

/// Which way a callout grows from its label point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Its right edge sits on the label point.
    Left,
    /// Its left edge sits on the label point.
    Right,
    /// Centred on the label point.
    Center,
}

/// What a decoration shape is, so the GUI paints it from its palette (no colours in the file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeClass {
    /// The device's body.
    Body,
    /// A recess (the wheel's slot, a panel's plate).
    Well,
    /// A line only, no fill.
    Outline,
}

/// How a drawn input names its input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputKey {
    /// `data-input`: an input id of this definition (`side12/KEY_1`, `hidpp/G1`).
    Id(String),
    /// `data-code`, in generic drawings only: a standard code (`BTN_LEFT`), matched to the device's
    /// input with that standard role.
    Code(String),
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub class: ShapeClass,
    /// The panel variant it belongs to (`<g data-variant>`), if any.
    pub variant: Option<String>,
    pub d: String,
    pub path: BezPath,
}

#[derive(Clone, Debug)]
pub struct DrawnInput {
    pub key: InputKey,
    pub variant: Option<String>,
    pub d: String,
    pub path: BezPath,
    /// Where the leader line touches the input. `None`: no leader, the value is shown inside the
    /// input at `label` (the Naga's side-panel tiles).
    pub anchor: Option<Point>,
    /// Where the callout sits, in drawing units.
    pub label: Point,
    pub side: Side,
}

impl DrawnInput {
    /// The input's width in drawing units: a value shown inside it fits in that.
    pub fn width(&self) -> f64 {
        self.path.bounding_box().width()
    }
}

/// One view of the device (`<g data-view>`); a drawing without views is one view, `main`.
#[derive(Clone, Debug)]
pub struct View {
    pub id: String,
    pub name: String,
    pub shapes: Vec<Shape>,
    pub inputs: Vec<DrawnInput>,
}

#[derive(Clone, Debug)]
pub struct Drawing {
    pub width: f64,
    pub height: f64,
    pub views: Vec<View>,
}

const ALLOWED: &[&str] = &["path", "rect", "circle", "ellipse", "line", "polygon", "g"];
const FORBIDDEN_ATTRS: &[&str] = &["transform", "style", "fill", "stroke"];

fn num(node: roxmltree::Node, attr: &str) -> Result<f64, String> {
    let v = node.attribute(attr).unwrap_or("0");
    v.parse::<f64>()
        .map_err(|_| format!("<{}>: bad number in `{attr}`: {v}", node.tag_name().name()))
}

fn point(text: &str, what: &str) -> Result<Point, String> {
    let mut it = text
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(str::parse::<f64>);
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) => Ok(Point::new(x, y)),
        _ => Err(format!("bad point in `{what}`: {text}")),
    }
}

/// One allowed element as a path.
fn shape_path(node: roxmltree::Node) -> Result<BezPath, String> {
    let tag = node.tag_name().name();
    Ok(match tag {
        "path" => {
            let d = node.attribute("d").ok_or("<path> without `d`")?;
            BezPath::from_svg(d).map_err(|e| format!("bad path data: {e:?}"))?
        }
        "rect" => {
            let (x, y) = (num(node, "x")?, num(node, "y")?);
            let (w, h) = (num(node, "width")?, num(node, "height")?);
            RoundedRect::new(x, y, x + w, y + h, num(node, "rx")?).to_path(0.1)
        }
        "circle" => Circle::new((num(node, "cx")?, num(node, "cy")?), num(node, "r")?).to_path(0.1),
        "ellipse" => Ellipse::new(
            (num(node, "cx")?, num(node, "cy")?),
            (num(node, "rx")?, num(node, "ry")?),
            0.0,
        )
        .to_path(0.1),
        "line" => {
            let mut p = BezPath::new();
            p.move_to((num(node, "x1")?, num(node, "y1")?));
            p.line_to((num(node, "x2")?, num(node, "y2")?));
            p
        }
        "polygon" => {
            let pts: Vec<f64> = node
                .attribute("points")
                .ok_or("<polygon> without `points`")?
                .split([' ', ','])
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.parse::<f64>()
                        .map_err(|_| format!("bad polygon point {s}"))
                })
                .collect::<Result<_, _>>()?;
            if pts.len() < 6 || !pts.len().is_multiple_of(2) {
                return Err("<polygon> needs at least 3 points".into());
            }
            let mut p = BezPath::new();
            p.move_to((pts[0], pts[1]));
            for xy in pts[2..].chunks(2) {
                p.line_to((xy[0], xy[1]));
            }
            p.close_path();
            p
        }
        other => return Err(format!("<{other}> isn't allowed")),
    })
}

impl Drawing {
    pub fn parse(svg: &str) -> Result<Drawing, String> {
        let doc = roxmltree::Document::parse(svg).map_err(|e| e.to_string())?;
        let root = doc.root_element();
        if root.tag_name().name() != "svg" {
            return Err("the root element isn't <svg>".into());
        }
        let vb: Vec<f64> = root
            .attribute("viewBox")
            .ok_or("missing viewBox")?
            .split([' ', ','])
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().map_err(|_| "bad viewBox".to_owned()))
            .collect::<Result<_, _>>()?;
        if vb.len() != 4 || vb[0] != 0.0 || vb[1] != 0.0 || vb[2] <= 0.0 || vb[3] <= 0.0 {
            return Err("viewBox must be `0 0 <width> <height>`".into());
        }
        let elements: Vec<_> = root.children().filter(|n| n.is_element()).collect();
        let explicit: Vec<_> = elements
            .iter()
            .filter(|n| n.attribute("data-view").is_some())
            .collect();
        let mut views = Vec::new();
        if explicit.is_empty() {
            let mut view = View {
                id: "main".into(),
                name: String::new(),
                shapes: Vec::new(),
                inputs: Vec::new(),
            };
            for n in &elements {
                collect(*n, None, &mut view)?;
            }
            views.push(view);
        } else {
            if explicit.len() != elements.len() {
                return Err("with views, every top-level element is a <g data-view>".into());
            }
            for n in explicit {
                check_element(*n)?;
                let id = n.attribute("data-view").unwrap_or_default().to_owned();
                if id.is_empty() || views.iter().any(|v: &View| v.id == id) {
                    return Err(format!("view `{id}`: empty or used twice"));
                }
                let mut view = View {
                    name: n.attribute("data-name").unwrap_or(&id).to_owned(),
                    id,
                    shapes: Vec::new(),
                    inputs: Vec::new(),
                };
                for c in n.children().filter(|c| c.is_element()) {
                    collect(c, None, &mut view)?;
                }
                views.push(view);
            }
        }
        Ok(Drawing {
            width: vb[2],
            height: vb[3],
            views,
        })
    }

    pub fn view(&self, id: &str) -> Option<&View> {
        self.views.iter().find(|v| v.id == id)
    }

    /// Scale and offset that fit the drawing into a box, centred, keeping its aspect.
    pub fn fit(&self, box_w: f64, box_h: f64) -> (f64, f64, f64) {
        let s = (box_w / self.width).min(box_h / self.height);
        (
            s,
            (box_w - self.width * s) / 2.0,
            (box_h - self.height * s) / 2.0,
        )
    }

    /// Checks a shipped drawing against its definition: every `data-input` is an input id of a
    /// role it has (the G910's main keys aren't listed in `inputs`), every variant is one of its
    /// variants, and no input is drawn twice in the same view and variant.
    pub fn check_against(&self, def: &Definition) -> Result<(), String> {
        for view in &self.views {
            let mut seen = BTreeSet::new();
            for input in &view.inputs {
                if let Some(v) = &input.variant
                    && !def.variants.contains_key(v)
                {
                    return Err(format!("view `{}`: no variant `{v}`", view.id));
                }
                let InputKey::Id(id) = &input.key else {
                    return Err(format!(
                        "view `{}`: `data-code` is for generic drawings",
                        view.id
                    ));
                };
                let parsed = InputId::parse(id).map_err(|e| format!("`{id}`: {e}"))?;
                let role_ok = match def.roles.get(parsed.role()) {
                    Some(role) => role.variants.is_none(),
                    None => def.variants.contains_key(parsed.role()),
                };
                if !role_ok {
                    return Err(format!("`{id}`: no role `{}`", parsed.role()));
                }
                if !seen.insert((id.clone(), input.variant.clone())) {
                    return Err(format!("view `{}`: `{id}` is drawn twice", view.id));
                }
            }
        }
        Ok(())
    }

    /// Checks a generic drawing: inputs are named by standard code (`data-code`) only.
    pub fn check_generic(&self) -> Result<(), String> {
        for input in self.views.iter().flat_map(|v| &v.inputs) {
            match &input.key {
                InputKey::Code(c) if Code::from_name(c.trim_end_matches(['+', '-'])).is_some() => {}
                other => {
                    return Err(format!(
                        "{other:?}: generic drawings use known `data-code`s"
                    ));
                }
            }
        }
        Ok(())
    }
}

impl View {
    /// The input under a point in drawing units, among those of `variant` (and those with none).
    /// Later inputs are on top, as in SVG.
    pub fn hit(&self, x: f64, y: f64, variant: Option<&str>) -> Option<&DrawnInput> {
        let p = Point::new(x, y);
        self.inputs
            .iter()
            .rev()
            .filter(|i| i.variant.is_none() || i.variant.as_deref() == variant)
            .find(|i| i.path.contains(p))
    }
}

fn check_element(node: roxmltree::Node) -> Result<(), String> {
    let tag = node.tag_name().name();
    if !ALLOWED.contains(&tag) {
        return Err(format!("<{tag}> isn't allowed"));
    }
    if let Some(a) = FORBIDDEN_ATTRS
        .iter()
        .find(|a| node.attribute(**a).is_some())
    {
        return Err(format!(
            "<{tag}>: `{a}` isn't allowed (colours come from the GUI's palette)"
        ));
    }
    Ok(())
}

fn collect(node: roxmltree::Node, variant: Option<&str>, view: &mut View) -> Result<(), String> {
    check_element(node)?;
    if node.tag_name().name() == "g" {
        if node.attribute("data-view").is_some() {
            return Err("<g data-view> only at the top level".into());
        }
        let v = match node.attribute("data-variant") {
            Some(_) if variant.is_some() => return Err("variants can't be nested".into()),
            Some(v) => Some(v),
            None => variant,
        };
        for c in node.children().filter(|c| c.is_element()) {
            collect(c, v, view)?;
        }
        return Ok(());
    }
    let path = shape_path(node)?;
    let variant = variant.map(str::to_owned);
    let key = match (node.attribute("data-input"), node.attribute("data-code")) {
        (Some(_), Some(_)) => return Err("`data-input` and `data-code` together".into()),
        (Some(id), None) => Some(InputKey::Id(id.to_owned())),
        (None, Some(code)) => Some(InputKey::Code(code.to_owned())),
        (None, None) => None,
    };
    let Some(key) = key else {
        let class = match node.attribute("class").unwrap_or("body") {
            "body" => ShapeClass::Body,
            "well" => ShapeClass::Well,
            "outline" => ShapeClass::Outline,
            other => return Err(format!("unknown class `{other}`")),
        };
        view.shapes.push(Shape {
            class,
            variant,
            d: path.to_svg(),
            path,
        });
        return Ok(());
    };
    let label = point(
        node.attribute("data-label")
            .ok_or_else(|| format!("{key:?}: missing `data-label`"))?,
        "data-label",
    )?;
    let anchor = node
        .attribute("data-anchor")
        .map(|a| point(a, "data-anchor"))
        .transpose()?;
    let side = match node.attribute("data-side").unwrap_or("right") {
        "left" => Side::Left,
        "right" => Side::Right,
        "center" => Side::Center,
        other => return Err(format!("{key:?}: `data-side` {other}")),
    };
    view.inputs.push(DrawnInput {
        key,
        variant,
        d: path.to_svg(),
        path,
        anchor,
        label,
        side,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
  <rect class="body" x="0" y="0" width="100" height="50" rx="8"/>
  <circle data-input="main/BTN_LEFT" data-anchor="20 20" data-label="5 10" data-side="left" cx="20" cy="20" r="10"/>
  <g data-variant="side12">
    <rect data-input="side12/KEY_1" data-label="60 25" x="50" y="15" width="20" height="20"/>
  </g>
</svg>"#;

    #[test]
    fn parses_views_variants_and_hits() {
        let d = Drawing::parse(SMALL).unwrap();
        assert_eq!(d.views.len(), 1);
        let v = &d.views[0];
        assert_eq!(v.shapes.len(), 1);
        assert_eq!(v.inputs.len(), 2);
        assert_eq!(v.inputs[1].variant.as_deref(), Some("side12"));
        assert!(v.inputs[1].anchor.is_none());
        let hit = |x, y, var| v.hit(x, y, var).map(|i| i.key.clone());
        assert_eq!(
            hit(20.0, 20.0, None),
            Some(InputKey::Id("main/BTN_LEFT".into()))
        );
        assert_eq!(hit(60.0, 25.0, None), None);
        assert_eq!(
            hit(60.0, 25.0, Some("side12")),
            Some(InputKey::Id("side12/KEY_1".into()))
        );
        assert_eq!(hit(95.0, 5.0, None), None);
    }

    #[test]
    fn refuses_what_the_renderer_doesnt_draw() {
        for (from, to) in [
            (
                "<rect class=\"body\"",
                "<rect transform=\"rotate(3)\" class=\"body\"",
            ),
            ("<rect class=\"body\"", "<rect fill=\"red\" class=\"body\""),
            ("<rect class=\"body\"", "<text>x</text><rect class=\"body\""),
            ("class=\"body\"", "class=\"shiny\""),
            (" data-label=\"5 10\"", ""),
            ("viewBox=\"0 0 100 50\"", "viewBox=\"10 0 100 50\""),
        ] {
            assert!(Drawing::parse(&SMALL.replace(from, to)).is_err(), "{to}");
        }
    }
}
