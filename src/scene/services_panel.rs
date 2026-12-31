use super::*;
use crate::services::{Status, Target};

const PAGE: usize = 18;
fn memory(bytes: u64) -> String {
    let mib = bytes as f64 / 1048576.;
    if mib >= 1024. {
        format!("{:.1} GiB", mib / 1024.)
    } else if mib < 1. && mib > 0. {
        "<1 MiB".into()
    } else {
        format!("{mib:.0} MiB")
    }
}
fn throughput(n: f32) -> String {
    if n < 1. {
        "0 B/s".into()
    } else if n < 1000. {
        format!("{n:.0} B/s")
    } else if n < 1e6 {
        format!("{:.0} KB/s", n / 1000.)
    } else if n < 1e9 {
        format!("{:.1} MB/s", n / 1e6)
    } else {
        format!("{:.1} GB/s", n / 1e9)
    }
}
fn percent(n: f32) -> String {
    if n > 0. && n < 0.05 {
        "<0.1%".into()
    } else {
        format!("{:.1}%", n.min(100.))
    }
}
pub(super) fn draw(at: [f32; 4], w: &World, c: &mut Rec) {
    let [x0, y0, pw, ph] = at;
    let (x, r) = (x0 + 30., x0 + pw - 30.);
    let (accent, warn) = (Config::color(&w.c.secondary), Config::color(&w.c.warning));
    let rows = &w.s.services.rows;
    let pages = rows.len().div_ceil(PAGE).max(1);
    let page = w.s.services.page % pages;
    let live = rows
        .iter()
        .filter(|r| matches!(r.status, Status::Live(_)))
        .count();
    let off = rows.iter().filter(|r| r.status == Status::Offline).count();
    let unknown = rows.len() - live - off;
    let y = y0 + 44.;
    let end = c.t(format!("{live} live"), x, y, 29., accent, Head);
    let end = c.t(
        format!("{off} offline"),
        end + 28.,
        y,
        24.,
        if off > 0 { warn } else { DIM },
        Head,
    );
    if unknown > 0 {
        c.t(format!("{unknown} unknown"), end + 24., y, 20., DIM, Text);
    }
    if pages > 1 {
        c.r(
            format!("{} / {pages}   >", page + 1),
            r,
            y,
            18.,
            accent,
            Rail,
        );
        c.zones
            .push(([x, y0, r - x, 60.], Action::Services((page + 1) % pages)));
    } else {
        c.r("LOCAL HOST", r, y, 17., DIM, Rail);
    }
    let (cpu, ram) = (r - 240., r - 123.);
    let y = y0 + 88.;
    c.t("SERVICE", x, y, 16., DIM, Rail);
    for (label, pos) in [("SOURCE", x + 293.), ("CPU", cpu), ("RAM", ram), ("I/O", r)] {
        c.r(label, pos, y, 16., DIM, Rail);
    }
    for (index, row) in rows.iter().skip(page * PAGE).take(PAGE).enumerate() {
        let y = y0 + 130. + index as f32 * 42.;
        c.b(x, y - 29., r - x, 1., OFF);
        let source = match &row.service.target {
            Target::Port(port) => format!(":{port}"),
            Target::Task(_) => "TASK".into(),
            Target::Process(_) => "PROC".into(),
            Target::Container(_) => "DOCKER".into(),
        };
        let (color, text) = match row.status {
            Status::Live(_) => (accent, INK),
            Status::Offline => (warn, DIM),
            Status::Unknown => (DIM, DIM),
        };
        c.b(x, y - 13., 7., 13., color);
        c.t(
            c.fit(&row.service.name, 198., 21., Bold),
            x + 18.,
            y,
            21.,
            text,
            Bold,
        );
        c.r(source, x + 293., y, 15., DIM, Rail);
        match row.status {
            Status::Live(u) => {
                let number =
                    |n: Option<f32>, fmt: fn(f32) -> String| n.map_or_else(|| "--".into(), fmt);
                c.r(number(u.cpu, percent), cpu, y, 19., INK, Text);
                c.r(memory(u.ram), ram, y, 19., INK, Text);
                c.r(number(u.rate, throughput), r, y, 19., INK, Text);
                if let Some(load) = u.cpu.filter(|n| *n > 0.) {
                    c.b(cpu - 72., y + 6., 72., 2., OFF);
                    c.b(cpu - 72., y + 6., (load * 0.72).clamp(1., 72.), 2., accent);
                }
            }
            Status::Offline => c.r("OFFLINE", r, y, 16., color, Rail),
            Status::Unknown => c.r("UNKNOWN", r, y, 16., color, Rail),
        }
    }
    if rows.is_empty() {
        c.t("Add services in config.json", x, y0 + 140., 22., DIM, Text);
    }
    let y = y0 + ph - 26.;
    c.b(x, y - 64., r - x, 1., OFF);
    c.t("HOST DISK", x, y - 31., 17., accent, Rail);
    c.r(
        format!("Read   {}", throughput(w.s.disk_read)),
        x + 367.,
        y - 31.,
        19.,
        INK,
        Text,
    );
    c.r(
        format!("Write   {}", throughput(w.s.disk_write)),
        r,
        y - 31.,
        19.,
        INK,
        Text,
    );
    c.t("Host I/O includes network traffic", x, y, 17., DIM, Text);
    c.r("Docker I/O is disk only", r, y, 17., DIM, Text);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_rows_are_reachable_and_unknown_is_not_offline() {
        let (c, p, h, mut s) = crate::demo::world();
        let l = State::default();
        s.services.rows.extend(crate::services::demo());
        s.services.rows.extend(crate::services::demo());
        s.services.rows[20].service.name = "Last".into();
        s.services.rows[20].status = Status::Unknown;
        let ink = Ink::new(std::path::Path::new("fonts"), &c.text_font, &c.display_font).unwrap();
        for page in 0..2 {
            s.services.page = page;
            let w = World {
                s: &s,
                h: &h,
                p: &p,
                l: &l,
                c: &c,
                now: 0.,
                off: 0,
                armed: false,
                statistics: false,
                usage_page: 0,
                group: None,
                left: true,
            };
            let mut rec = Rec {
                ink: &ink,
                ops: vec![],
                zones: vec![],
            };
            draw([0., 44., 700., 952.], &w, &mut rec);
            let has = |label: &str| {
                rec.ops
                    .iter()
                    .any(|op| matches!(op,Op::Text{s,..} if s==label))
            };
            assert!(has("15 live") && has("5 offline") && has("1 unknown") && has("HOST DISK"));
            assert_eq!(has("Last"), page == 1);
            assert_eq!(has("UNKNOWN"), page == 1);
            assert!(rec
                .zones
                .iter()
                .any(|(_, a)| *a == Action::Services(1 - page)));
        }
    }
}
