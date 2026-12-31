//! Reads the themes of VPX 10.9 (layout.yaml) and evaluates their text templates.

use crate::config::Fit;
use serde_yaml_ng::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Table(String),
    File(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trigger {
    Show,
    NavLeft,
    NavRight,
    CatLeft,
    CatRight,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub file: Option<String>,
    pub scale: f32,
    pub color: Option<[f32; 4]>,
    /// Line below headings
    pub line: bool,
}

#[derive(Clone, Debug)]
pub struct TextSpec {
    pub font: Font,
    pub color: [f32; 4],
    pub background: Option<[f32; 4]>,
    pub padding: [f32; 4],
    pub markdown: String,
    pub h: [Style; 3],
    pub strong: Style,
    pub emphasis: Style,
}

#[derive(Clone, Debug)]
pub struct WheelSpec {
    pub vertical: bool,
    pub rotation: f32,
    pub pivot: f32,
    pub cells: usize,
    pub alpha: f32,
    pub band: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// rotation None: automatic
    Media { source: Source, fit: Fit, blur: bool, rotation: Option<f32> },
    Text(Box<TextSpec>),
    Wheel(WheelSpec),
    List(Font),
}

#[derive(Clone, Debug)]
pub struct Font {
    pub file: String,
    pub size: f32,
}

#[derive(Clone, Debug)]
pub struct Element {
    pub rect: [f32; 4],
    pub attract: bool,
    pub start: Vec<Trigger>,
    pub stop: Vec<Trigger>,
    pub visible: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub dir: PathBuf,
    pub aspect: f32,
    pub elements: Vec<Element>,
}

const BUILTIN: &str = include_str!("default-layout.yaml");

/// All themes found (name, folder)
pub fn discover(vpx_exe: &str) -> Vec<(String, PathBuf)> {
    let root = Path::new(vpx_exe).parent().map(|d| d.join("assets").join("frontend"));
    let mut out: Vec<(String, PathBuf)> = root
        .into_iter()
        .filter_map(|r| std::fs::read_dir(r).ok())
        .flat_map(|r| r.flatten())
        .map(|e| e.path())
        .filter(|p| !layouts(p).is_empty())
        .map(|p| (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), p))
        .collect();
    out.sort_by_key(|t| t.0.to_lowercase());
    out
}

/// Layouts of a folder with their aspect ratio; 0 stands for "like the screen".
fn layouts(dir: &Path) -> Vec<(f32, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            let s = n.strip_prefix("layout")?.strip_suffix(".yaml")?;
            if s.is_empty() {
                return Some((0.0, e.path()));
            }
            let (a, b) = s.strip_prefix('-')?.split_once('x')?;
            let (a, b): (f32, f32) = (a.parse().ok()?, b.parse().ok()?);
            (a > 0.0 && b > 0.0).then(|| (a / b, e.path()))
        })
        .collect()
}

fn nearest(mut l: Vec<(f32, PathBuf)>, aspect: f32) -> Option<(f32, PathBuf)> {
    // In a tie the wider variant wins, the layout without a ratio is only a fallback
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    let fallback = l.iter().find(|x| x.0 == 0.0).cloned();
    let distance = |x: &(f32, PathBuf)| (x.0 / aspect).ln().abs();
    l.into_iter().filter(|x| x.0 > 0.0).min_by(|a, b| distance(a).total_cmp(&distance(b))).or(fallback)
}

impl Theme {
    pub fn load(found: &[(String, PathBuf)], name: &str, aspect: f32) -> (Self, Option<String>) {
        let dir = found
            .iter()
            .find(|t| !name.is_empty() && t.0.eq_ignore_ascii_case(name))
            .or_else(|| found.iter().find(|t| t.0.eq_ignore_ascii_case("base")))
            .or(found.first());
        let mut error = None;
        if let Some((n, dir)) = dir
            && let Some((a, file)) = nearest(layouts(dir), aspect)
        {
            let text = std::fs::read_to_string(&file).map_err(|e| e.to_string());
            match text.and_then(|t| parse(&t, dir)) {
                Ok(elements) => return (Self { dir: dir.clone(), aspect: if a > 0.0 { a } else { aspect }, elements }, None),
                Err(e) => error = Some(format!("Theme {n}: {e}")),
            }
        }
        let elements = parse(BUILTIN, Path::new("")).expect("eingebautes Layout");
        (Self { dir: PathBuf::new(), aspect, elements }, error)
    }
}

fn num(v: &Value) -> Option<f32> {
    v.as_f64().map(|f| f as f32)
}

fn nums(v: &Value) -> Vec<f32> {
    v.as_sequence().map(|s| s.iter().filter_map(num).collect()).unwrap_or_default()
}

fn color(v: &Value) -> Option<[f32; 4]> {
    let n = nums(v);
    (n.len() >= 3).then(|| [n[0], n[1], n[2], n.get(3).copied().unwrap_or(1.0)])
}

fn font(v: &Value, default: f32) -> Font {
    Font {
        file: v.get("file").and_then(Value::as_str).unwrap_or("").into(),
        size: num(v).or_else(|| v.get("size").and_then(num)).unwrap_or(default),
    }
}

fn triggers(v: Option<&Value>, default: &[Trigger]) -> Vec<Trigger> {
    let Some(v) = v else { return default.to_vec() };
    let one = |v: &Value| {
        Some(match v.as_str()? {
            "show" => Trigger::Show,
            "nav-left" => Trigger::NavLeft,
            "nav-right" => Trigger::NavRight,
            "nav-cat-left" => Trigger::CatLeft,
            "nav-cat-right" => Trigger::CatRight,
            _ => return None,
        })
    };
    match v.as_sequence() {
        Some(s) => s.iter().filter_map(one).collect(),
        None => one(v).into_iter().collect(),
    }
}

fn parse(text: &str, dir: &Path) -> Result<Vec<Element>, String> {
    let doc: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    let list = doc.get("elements").and_then(Value::as_sequence).ok_or("'elements' is missing")?;
    Ok(list.iter().filter_map(|e| element(e, dir)).collect())
}

fn element(e: &Value, dir: &Path) -> Option<Element> {
    let null = Value::Null;
    let g = |k: &str| e.get(k).unwrap_or(&null);
    let f = |k: &str, d: f32| num(g(k)).unwrap_or(d);
    let style = |k: &str, scale: f32, line: bool, bold: bool| {
        let v = g(k);
        Style {
            file: v.get("file").and_then(Value::as_str).map(String::from).or(bold.then(|| "builtin:bold".into())),
            scale: v.get("scale").and_then(num).unwrap_or(scale),
            color: v.get("color").and_then(color),
            line: v.get("separator").and_then(Value::as_bool).unwrap_or(line),
        }
    };
    // Since the end of December 2026, the themes also say what the backglass, score view and topper show.
    // These have windows of their own here and do not belong on the playfield.
    if e.get("display").is_some_and(|d| !d.as_str().is_some_and(|d| d.eq_ignore_ascii_case("playfield"))) {
        return None;
    }
    let kind = match g("type").as_str()? {
        "media" => {
            let s = g("source").as_str()?;
            let source = match s.strip_prefix("table-type:") {
                Some(t) => Source::Table(t.into()),
                None => Source::File(dir.join(s.strip_prefix("theme-file:")?)),
            };
            Kind::Media {
                source,
                fit: match g("fit").as_str() {
                    Some("cover") => Fit::Cover,
                    Some("stretch") => Fit::Stretch,
                    _ => Fit::Contain,
                },
                blur: g("blur").as_bool().unwrap_or(false),
                rotation: if g("rotation").as_str() == Some("auto") { None } else { Some(f("rotation", 0.0)) },
            }
        }
        "text" => Kind::Text(Box::new(TextSpec {
            font: font(g("font"), 0.02),
            color: color(g("color")).unwrap_or([1.0; 4]),
            background: color(g("background")),
            padding: match (num(g("padding")), &nums(g("padding"))[..]) {
                (Some(p), _) => [p; 4],
                (_, [x, y]) => [*x, *y, *x, *y],
                (_, [l, t, r, b]) => [*l, *t, *r, *b],
                _ => [0.0; 4],
            },
            markdown: g("markdown").as_str()?.into(),
            h: [style("h1", 20.0 / 13.0, true, true), style("h2", 18.0 / 13.0, true, true), style("h3", 15.0 / 13.0, false, true)],
            strong: style("strong", 1.0, false, true),
            emphasis: style("emphasis", 1.0, false, false),
        })),
        "wheel" => {
            let points = g("band").as_sequence().map(|s| s.iter().filter_map(|p| nums(p).try_into().ok()).collect());
            let mut band: Vec<[f32; 3]> = points.unwrap_or_default();
            if band.is_empty() {
                band = vec![[0.0, 0.0, 1.0], [1.0, 0.0, 1.0]];
            }
            band.sort_by(|a, b| a[0].total_cmp(&b[0]));
            Kind::Wheel(WheelSpec {
                vertical: g("orientation").as_str() == Some("vertical"),
                rotation: f("rotation", 0.0),
                pivot: f("pivot", -1.0),
                cells: (f("cells", 7.0) as usize).clamp(1, 31),
                alpha: f("unselected-alpha", 1.0).clamp(0.0, 1.0),
                band,
            })
        }
        "list" => Kind::List(font(g("font"), 0.03)),
        _ => return None,
    };
    let start = triggers(e.get("start-trigger"), &[Trigger::Show]);
    Some(Element {
        rect: nums(g("rect")).try_into().unwrap_or([0.0; 4]),
        attract: g("attract").as_bool().unwrap_or(false),
        visible: start.contains(&Trigger::Show),
        start,
        stop: triggers(e.get("stop-trigger"), &[]),
        kind,
    })
}

/// Linear interpolation of the band at position x
pub fn band_at(band: &[[f32; 3]], x: f32) -> (f32, f32) {
    let (first, last) = (band[0], band[band.len() - 1]);
    if x <= first[0] {
        return (first[1], first[2]);
    }
    for w in band.windows(2) {
        if x <= w[1][0] {
            let t = (x - w[0][0]) / (w[1][0] - w[0][0]).max(1e-6);
            return (w[0][1] + (w[1][1] - w[0][1]) * t, w[0][2] + (w[1][2] - w[0][2]) * t);
        }
    }
    (last[1], last[2])
}

/// Evaluates {placeholder} and {#condition}…{/condition}.
/// `value` returns None for unknown names and an empty text for missing values.
pub fn expand(t: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(j) = rest.find('}') else { break };
        let key = &rest[1..j];
        if let Some(k) = key.strip_prefix('#') {
            let close = format!("{{/{k}}}");
            if let Some(e) = rest[j + 1..].find(&close) {
                if value(k).is_some_and(|v| !v.is_empty()) {
                    out.push_str(&expand(&rest[j + 1..j + 1 + e], value));
                }
                rest = &rest[j + 1 + e + close.len()..];
                continue;
            }
        } else if let Some(v) = value(key) {
            out.push_str(&v);
            rest = &rest[j + 1..];
            continue;
        }
        // Unknown parts stay as they are
        out.push_str(&rest[..=j]);
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        let v = |k: &str| match k {
            "title" => Some("24".to_string()),
            "year" => Some("2009".into()),
            "manufacturer" | "no-media:Logo" => Some(String::new()),
            "media:Logo" => Some("1".into()),
            _ => None,
        };
        assert_eq!(expand("# {title}{#year}{#manufacturer} {/manufacturer}({year}){/year} {foo}", &v), "# 24(2009) {foo}");
        assert_eq!(expand("{#no-media:Logo}a{/no-media:Logo}{#media:Logo}b{/media:Logo}{offen", &v), "b{offen");
    }

    #[test]
    fn picks_aspect() {
        let l = || vec![(0.0, "x".into()), (9.0 / 16.0, "hoch".into()), (21.0 / 9.0, "breit".into())];
        assert_eq!(nearest(l(), 1064.0 / 1440.0).unwrap().1, PathBuf::from("hoch"));
        assert_eq!(nearest(l(), 16.0 / 9.0).unwrap().1, PathBuf::from("breit"));
    }

    #[test]
    fn only_elements_of_the_playfield() {
        let one = |more: &str| {
            let e = parse(&format!("elements:\n  - type: media\n    rect: [0, 0, 1, 1]\n    source: table-type:Topper\n{more}"), Path::new("")).unwrap();
            e.len()
        };
        let fit = |f: &str| {
            let e = parse(&format!("elements:\n  - type: media\n    rect: [0, 0, 1, 1]\n    source: table-type:Topper\n    fit: {f}\n"), Path::new("")).unwrap();
            if let Kind::Media { fit, .. } = e[0].kind { fit } else { unreachable!() }
        };
        assert_eq!([fit("contain"), fit("cover"), fit("stretch")], [Fit::Contain, Fit::Cover, Fit::Stretch]);
        assert_eq!((one(""), one("    display: Playfield\n"), one("    display: \"playfield\"\n")), (1, 1, 1));
        assert_eq!((one("    display: Backglass\n"), one("    display: ScoreView\n"), one("    display: topper\n"), one("    display: Unbekannt\n")), (0, 0, 0, 0));
    }

    #[test]
    fn builtin_and_band() {
        assert!(parse(BUILTIN, Path::new("")).unwrap().len() >= 4);
        assert_eq!(band_at(&[[0.0, 0.0, 1.0], [1.0, 1.0, 3.0]], 0.5), (0.5, 2.0));
    }

    /// Reads all themes of the local VPX installation, if there is one.
    #[test]
    fn installed_themes() {
        let Some(exe) = crate::win::registered_vpx() else { return };
        for (n, d) in discover(&exe) {
            for (_, f) in layouts(&d) {
                let e = parse(&std::fs::read_to_string(&f).unwrap(), &d).unwrap_or_else(|e| panic!("{n}: {e}"));
                assert!(e.iter().any(|e| matches!(e.kind, Kind::Wheel(_))), "{n}");
            }
        }
    }
}
