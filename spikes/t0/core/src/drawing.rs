//! Device drawings loaded from SVG files: decoration shapes plus clickable inputs with callouts.
//!
//! Every shape (path, rect, circle) is normalised to an SVG path string (`d`) and a `kurbo::BezPath`,
//! so a toolkit can draw it from the string (Slint) or from the path elements (iced), and hit-testing
//! is the same in both builds.

use kurbo::{BezPath, Circle, PathEl, Point, RoundedRect, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The callout's right edge sits on the label point (it grows to the left).
    Left,
    /// The callout's left edge sits on the label point.
    Right,
    /// The callout is centred on the label point.
    Center,
}

#[derive(Clone, Debug)]
pub struct BodyShape {
    pub class: String,
    pub d: String,
    pub path: BezPath,
}

#[derive(Clone, Debug)]
pub struct Hotspot {
    pub id: String,
    pub name: String,
    pub default: String,
    pub d: String,
    pub path: BezPath,
    /// Where the leader line touches the input, in drawing units.
    pub anchor: Point,
    /// Where the callout sits, in drawing units.
    pub label: Point,
    pub side: Side,
}

impl Hotspot {
    /// The end of the leader line on the callout side (a small gap from the callout box).
    pub fn lead_start(&self) -> Point {
        match self.side {
            Side::Left => Point::new(self.label.x + 2.0, self.label.y),
            Side::Right => Point::new(self.label.x - 2.0, self.label.y),
            Side::Center => Point::new(self.label.x, self.label.y + 12.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Drawing {
    pub width: f64,
    pub height: f64,
    pub body: Vec<BodyShape>,
    pub hotspots: Vec<Hotspot>,
}

#[derive(Debug)]
pub struct DrawingError(pub String);

impl std::fmt::Display for DrawingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "drawing: {}", self.0)
    }
}
impl std::error::Error for DrawingError {}

fn err(msg: impl Into<String>) -> DrawingError {
    DrawingError(msg.into())
}

fn num(node: roxmltree::Node, attr: &str) -> Result<f64, DrawingError> {
    node.attribute(attr)
        .unwrap_or("0")
        .parse::<f64>()
        .map_err(|_| err(format!("bad number in {attr}")))
}

fn point(node: roxmltree::Node, attr: &str) -> Result<Point, DrawingError> {
    let v = node.attribute(attr).ok_or_else(|| err(format!("missing {attr}")))?;
    let mut it = v.split([' ', ',']).filter(|s| !s.is_empty()).map(str::parse::<f64>);
    match (it.next(), it.next()) {
        (Some(Ok(x)), Some(Ok(y))) => Ok(Point::new(x, y)),
        _ => Err(err(format!("bad point in {attr}: {v}"))),
    }
}

/// Converts one SVG element to a path.
fn shape_path(node: roxmltree::Node) -> Result<BezPath, DrawingError> {
    match node.tag_name().name() {
        "path" => {
            let d = node.attribute("d").ok_or_else(|| err("path without d"))?;
            BezPath::from_svg(d).map_err(|e| err(format!("bad path data: {e:?}")))
        }
        "rect" => {
            let (x, y, w, h) = (num(node, "x")?, num(node, "y")?, num(node, "width")?, num(node, "height")?);
            let rx = num(node, "rx")?;
            Ok(RoundedRect::new(x, y, x + w, y + h, rx).to_path(0.1))
        }
        "circle" => {
            let c = Circle::new((num(node, "cx")?, num(node, "cy")?), num(node, "r")?);
            Ok(c.to_path(0.1))
        }
        other => Err(err(format!("unsupported element <{other}>"))),
    }
}

impl Drawing {
    pub fn parse(svg: &str) -> Result<Self, DrawingError> {
        let doc = roxmltree::Document::parse(svg).map_err(|e| err(e.to_string()))?;
        let root = doc.root_element();
        let vb: Vec<f64> = root
            .attribute("viewBox")
            .ok_or_else(|| err("missing viewBox"))?
            .split_whitespace()
            .map(|s| s.parse().map_err(|_| err("bad viewBox")))
            .collect::<Result<_, _>>()?;
        if vb.len() != 4 {
            return Err(err("bad viewBox"));
        }
        let group = |id: &str| {
            root.children()
                .find(|n| n.is_element() && n.attribute("id") == Some(id))
                .ok_or_else(|| err(format!("missing <g id=\"{id}\">")))
        };
        let mut body = Vec::new();
        for n in group("body")?.children().filter(|n| n.is_element()) {
            let path = shape_path(n)?;
            body.push(BodyShape { class: n.attribute("class").unwrap_or("body").to_owned(), d: path.to_svg(), path });
        }
        let mut hotspots = Vec::new();
        for n in group("inputs")?.children().filter(|n| n.is_element()) {
            let path = shape_path(n)?;
            let side = match n.attribute("data-side").unwrap_or("right") {
                "left" => Side::Left,
                "center" => Side::Center,
                _ => Side::Right,
            };
            hotspots.push(Hotspot {
                id: n.attribute("id").ok_or_else(|| err("input without id"))?.to_owned(),
                name: n.attribute("data-name").unwrap_or_default().to_owned(),
                default: n.attribute("data-default").unwrap_or_default().to_owned(),
                d: path.to_svg(),
                path,
                anchor: point(n, "data-anchor")?,
                label: point(n, "data-label")?,
                side,
            });
        }
        Ok(Drawing { width: vb[2], height: vb[3], body, hotspots })
    }

    /// The input under a point given in drawing units. Later inputs are on top, as in SVG.
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let p = Point::new(x, y);
        self.hotspots.iter().rposition(|h| h.path.contains(p))
    }

    /// Scale and offset that fit the drawing into a box of the given size, centred, keeping its aspect.
    pub fn fit(&self, box_w: f64, box_h: f64) -> (f64, f64, f64) {
        let s = (box_w / self.width).min(box_h / self.height);
        (s, (box_w - self.width * s) / 2.0, (box_h - self.height * s) / 2.0)
    }

    pub fn naga_top() -> Self {
        Self::parse(include_str!("../assets/naga-top.svg")).expect("built-in drawing")
    }
    pub fn xbox() -> Self {
        Self::parse(include_str!("../assets/xbox.svg")).expect("built-in drawing")
    }
}

/// Path elements in a toolkit-friendly form (absolute move/line/cubic/quad/close).
pub fn elements(path: &BezPath) -> impl Iterator<Item = PathEl> + '_ {
    path.elements().iter().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_hits() {
        let d = Drawing::naga_top();
        assert_eq!(d.hotspots.len(), 7);
        let i = d.hit(320.0, 100.0).unwrap();
        assert_eq!(d.hotspots[i].id, "wclick");
        let i = d.hit(260.0, 150.0).unwrap();
        assert_eq!(d.hotspots[i].id, "left");
        assert!(d.hit(10.0, 10.0).is_none());
        assert_eq!(Drawing::xbox().hotspots.len(), 17);
    }
}
