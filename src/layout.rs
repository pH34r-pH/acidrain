//! Profiles are data. Resolve geometry once per layout or monitor change.
use crate::{cfg, gfx::Px, scene::Id};
use serde::Deserialize;
use std::{io, path::PathBuf};
use windows::Win32::Foundation::RECT;

pub const CLASSIC: &str = include_str!("../layouts/classic.json");
pub const NETRUNNER: &str = include_str!("../layouts/netrunner.json");
const BUILTINS: [(&str, &str); 2] = [("classic", CLASSIC), ("netrunner", NETRUNNER)];

#[derive(Clone, Copy, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    CityLeft,
    CityRight,
    Cube,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}
impl Anchor {
    fn fraction(self) -> (f32, f32) {
        use Anchor::*;
        let x = match self {
            TopLeft | Left | BottomLeft => 0.,
            Top | Center | Bottom => 0.5,
            _ => 1.,
        };
        let y = match self {
            TopLeft | Top | TopRight => 0.,
            Left | Center | Right => 0.5,
            _ => 1.,
        };
        (x, y)
    }
}

fn unit() -> f32 {
    1.
}
fn first() -> usize {
    1
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    #[serde(default = "first")]
    single: usize,
    screens: Vec<Display>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub background: Background,
    pub panels: Vec<Slot>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub panel: Id,
    #[serde(default)]
    anchor: Anchor,
    #[serde(default)]
    offset: [f32; 2],
    #[serde(default = "unit")]
    scale: f32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub group: Option<usize>,
    #[serde(default)]
    pub reverse: bool,
}
pub const RAIL: f32 = 44.;
pub struct Placement {
    pub rect: Px,
    pub scale: f32,
    pub content: [f32; 4],
}
impl Placement {
    pub fn local(&self, x: i32, y: i32) -> (f32, f32) {
        (
            (x - self.rect.x) as f32 / self.scale,
            (y - self.rect.y) as f32 / self.scale,
        )
    }
}
impl Slot {
    fn bounds(&self) -> [f32; 4] {
        let (w, h) = self.panel.size();
        let h = h + if self.title.is_some() { RAIL } else { 0. };
        let (w, h) = (w * self.scale, h * self.scale);
        let (ax, ay) = self.anchor.fraction();
        [
            (2560. - w) * ax + self.offset[0],
            (1440. - h) * ay + self.offset[1],
            w,
            h,
        ]
    }
    pub fn place(&self, monitor: RECT, work: RECT) -> Placement {
        let (ww, wh) = (
            (work.right - work.left) as f32,
            (work.bottom - work.top) as f32,
        );
        let unit = (ww / 2560.).min(wh / 1440.);
        let [x, y, w, h] = self.bounds();
        // Stretch the free space between placements, never the text or click targets.
        let fit = |pos: f32, size: f32, span: f32, pixels: f32, origin: i32| {
            let gap = span - size;
            let start = if gap > 0. {
                pos / gap * (pixels - size * unit)
            } else {
                0.
            };
            (
                origin + start.round() as i32,
                ((start + size * unit).round() - start.round()).max(1.) as i32,
            )
        };
        let (x, w) = fit(x, w, 2560., ww, work.left - monitor.left);
        let (y, h) = fit(y, h, 1440., wh, work.top - monitor.top);
        let (cw, ch) = self.panel.size();
        Placement {
            rect: Px { x, y, w, h },
            scale: unit * self.scale,
            content: [0., if self.title.is_some() { RAIL } else { 0. }, cw, ch],
        }
    }
}
fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}
impl Layout {
    pub fn screen(&self, index: usize, count: usize) -> &Display {
        &self.screens[if count == 1 {
            self.single - 1
        } else {
            index % self.screens.len()
        }]
    }
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let layout: Self =
            serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))?;
        if !(1..=layout.screens.len()).contains(&layout.single) {
            return Err(invalid("single must select an existing screen"));
        }
        for (i, screen) in layout.screens.iter().enumerate() {
            let mut eq = false;
            for (j, p) in screen.panels.iter().enumerate() {
                let error = |why: &str| {
                    invalid(format!(
                        "screen {}, panel {} ({:?}): {why}",
                        i + 1,
                        j + 1,
                        p.panel
                    ))
                };
                if !(0.25..=4.).contains(&p.scale) {
                    return Err(error("scale must be 0.25 to 4"));
                }
                if p.title
                    .as_ref()
                    .is_some_and(|v| v.chars().any(char::is_control) || v.chars().count() > 120)
                {
                    return Err(error("use a single-line title of up to 120 characters"));
                }
                if p.panel == Id::Spectrum {
                    if eq || p.title.is_some() {
                        return Err(error("only one spectrum per screen, without a title"));
                    }
                    eq = true;
                } else if p.reverse {
                    return Err(error("reverse is for spectrum only"));
                }
                if p.group.is_some() && !matches!(p.panel, Id::Apps | Id::Act) {
                    return Err(error("group is for apps and alerts only"));
                }
                let [x, y, w, h] = p.bounds();
                if x < 0. || y < 0. || x + w > 2560. || y + h > 1440. {
                    return Err(error("out of bounds"));
                }
                for earlier in &screen.panels[..j] {
                    let [a, b, c, d] = earlier.bounds();
                    if x < a + c && a < x + w && y < b + d && b < y + h {
                        return Err(error(&format!("overlaps {:?}", earlier.panel)));
                    }
                }
            }
        }
        Ok(layout)
    }
    pub fn load(name: &str) -> io::Result<Self> {
        let path = path(name)?;
        if let Some(data) = cfg::read_optional(&path)? {
            return Self::parse(&data);
        }
        Self::builtin(name)
    }
    pub fn builtin(name: &str) -> io::Result<Self> {
        let data = BUILTINS
            .iter()
            .find(|(key, _)| *key == name)
            .ok_or_else(|| invalid(format!("unknown layout {name}")))?;
        Self::parse(data.1.as_bytes())
    }
}
pub fn path(name: &str) -> io::Result<PathBuf> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(invalid("use letters, digits, - or _ for layout names"));
    }
    Ok(cfg::home()
        .join(".acidrain/layouts")
        .join(format!("{name}.json")))
}
pub fn install() -> io::Result<()> {
    std::fs::create_dir_all(cfg::dir().join("layouts"))?;
    for (key, data) in BUILTINS {
        let path = path(key)?;
        if !path.exists() {
            cfg::replace(&path, None, data.as_bytes())?
        }
    }
    Ok(())
}
pub fn names() -> Vec<String> {
    let mut out: Vec<_> = BUILTINS.iter().map(|(name, _)| name.to_string()).collect();
    for entry in std::fs::read_dir(cfg::dir().join("layouts"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let file = entry.path();
        if let Some(name) = file.file_stem().and_then(|v| v.to_str()) {
            if file.extension().is_some_and(|v| v == "json")
                && path(name).is_ok()
                && !out.iter().any(|s| s.eq_ignore_ascii_case(name))
            {
                out.push(name.into())
            }
        }
    }
    out[BUILTINS.len()..].sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classic_matches_original_desktop_and_repeats_for_extra_displays() {
        let layout = Layout::builtin("classic").unwrap();
        let full = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let positions = |i, n| {
            layout
                .screen(i, n)
                .panels
                .iter()
                .map(|p| {
                    let Px { x, y, w, h } = p.place(full, full).rect;
                    (p.panel, [x, y, w, h])
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            positions(0, 2),
            [
                (Id::Clock, [0, 0, 700, 330]),
                (Id::Apps, [0, 1300, 820, 140]),
                (Id::Chat, [1860, 0, 700, 1440]),
                (Id::Spectrum, [880, 1312, 800, 128])
            ]
        );
        assert_eq!(
            positions(1, 2),
            [
                (Id::Machine, [0, 0, 440, 700]),
                (Id::Limits, [1580, 0, 980, 520]),
                (Id::Act, [1840, 520, 720, 230]),
                (Id::Git, [1860, 1230, 700, 210]),
                (Id::Spectrum, [880, 1312, 800, 128])
            ]
        );
        assert_eq!(positions(0, 1), positions(1, 2));
        assert_eq!(positions(2, 3), positions(0, 2));
    }
    #[test]
    fn interactive_panels_stay_inside_work_area() {
        for name in ["classic", "netrunner"] {
            let profile = Layout::builtin(name).unwrap();
            for (width, height) in [(1920, 1080), (3440, 1440), (1080, 1920), (2560, 1440)] {
                let display = RECT {
                    left: -width,
                    top: -10,
                    right: 0,
                    bottom: height - 10,
                };
                let work = RECT {
                    left: -width + 40,
                    top: 0,
                    right: 0,
                    bottom: height - 70,
                };
                for screen in &profile.screens {
                    let mut prior = vec![];
                    for p in &screen.panels {
                        let place = p.place(display, work);
                        let Px { x, y, w, h } = place.rect;
                        assert!(x >= 40 && x + w <= width && y >= 10 && y + h <= height - 60);
                        for &Px {
                            x: a,
                            y: b,
                            w: c,
                            h: d,
                        } in &prior
                        {
                            assert!(x >= a + c || y >= b + d || x + w <= a || y + h <= b);
                        }
                        prior.push(place.rect);
                        let (lx, ly) = place.local(x + w / 2, y + h / 2);
                        assert!((lx - place.content[2] * 0.5).abs() * place.scale <= 1.);
                        assert!(
                            (ly - (place.content[1] + place.content[3]) * 0.5).abs() * place.scale
                                <= 1.
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn custom_layout_is_not_tied_to_a_monitor_pair_or_required_panels() {
        let profile = Layout::parse(
            br#"{"screens":[{"background":"cube","panels":[
            {"panel":"usage","anchor":"center","scale":1.25,"group_bad":0}]}]}"#,
        );
        assert!(profile.is_err());
        let profile = Layout::parse(
            br#"{"screens":[{"background":"cube","panels":[
            {"panel":"usage","anchor":"center","scale":1.25}]}]}"#,
        )
        .unwrap();
        let full = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        assert_eq!(
            profile.screen(3, 4).panels[0].place(full, full).rect,
            Px {
                x: 668,
                y: 395,
                w: 1225,
                h: 650
            }
        );
    }
    #[test]
    fn malformed_profiles_cannot_replace_the_active_layout() {
        for data in [
            r#"{"screens":[]}"#,
            r#"{"single":2,"screens":[{"background":"cube","panels":[]}]}"#,
            r#"{"screens":[{"background":"cube","panels":[{"panel":"clock","scale":0}]}]}"#,
            r#"{"screens":[{"background":"cube","panels":[{"panel":"clock","offset":[-1,0]}]}]}"#,
            r#"{"screens":[{"background":"cube","panels":[{"panel":"apps"},{"panel":"machine"}]}]}"#,
            r#"{"screens":[{"background":"cube","panels":[{"panel":"spectrum"},{"panel":"spectrum","anchor":"bottom"}]}]}"#,
        ] {
            assert!(Layout::parse(data.as_bytes()).is_err(), "{data}");
        }
        assert!(path("../other").is_err());
    }
}
