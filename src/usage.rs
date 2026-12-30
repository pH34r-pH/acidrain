//! Project only the display fields from the local T3 usage CLI. Never save raw
//! responses (account identifiers, email, filesystem paths) in the desktop plan.
use crate::{
    cfg,
    plan::{self, Meter, Window},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub used: bool,
    pub offline: bool,
    pub tokens_at: f64,
    pub groups: Vec<Group>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Group {
    pub source: String,
    pub title: String,
    pub account: String,
    pub at: f64,
    pub stale: bool,
    pub entries: Vec<(String, f64)>,
}

fn text(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|v| !v.is_control())
        .take(180)
        .collect()
}
fn timestamp(v: &Value) -> f64 {
    v.as_str().and_then(cfg::parse_time).unwrap_or_default()
}
fn percent(v: &Value) -> Option<f64> {
    Some(
        v["usedPercent"]
            .as_f64()
            .or_else(|| Some(100. - v["remainingPercent"].as_f64()?))?
            .clamp(0., 100.),
    )
}
fn provider(driver: &str) -> &str {
    if driver == "claudeAgent" {
        "claude"
    } else {
        driver
    }
}

fn window(v: &Value) -> Option<Window> {
    let hours = v["windowDurationMins"]
        .as_f64()
        .map(|m| m / 60.)
        .unwrap_or_else(|| match v["kind"].as_str() {
            Some("monthly") => 720.,
            Some("weekly") => 168.,
            Some("daily") => 24.,
            _ => 0.,
        });
    let label = text(v, "label");
    Some(Window {
        name: if label.is_empty() {
            text(v, "id")
        } else {
            label
        },
        used: percent(v)?,
        hours,
        resets_at: timestamp(&v["resetsAt"]),
        seen: vec![],
    })
}

type Daily = (Vec<f64>, Vec<f64>);

fn daily(report: &Value, today: i64) -> Option<BTreeMap<String, Daily>> {
    let mut out = BTreeMap::new();
    for b in report["buckets"].as_array()? {
        let Some(day) = b["day"]
            .as_str()
            .and_then(|d| cfg::parse_time(&format!("{d}T00:00:00Z")))
        else {
            continue;
        };
        let age = today - (day / 86400.) as i64;
        if !(0..28).contains(&age) {
            continue;
        }
        let Some(id) = b["provider"].as_str() else {
            continue;
        };
        let (usd, tokens) = out
            .entry(provider(id).to_owned())
            .or_insert_with(|| (vec![0.; 28], vec![0.; 28]));
        let i = 27 - age as usize;
        usd[i] += b["costUsd"].as_f64().unwrap_or_default();
        // T3's output already includes reasoning.
        for field in [
            "uncachedInputTokens",
            "cachedInputTokens",
            "cacheCreationTokens",
            "outputTokens",
        ] {
            tokens[i] += b["totals"][field].as_f64().unwrap_or_default();
        }
    }
    Some(out)
}

// Only deserialize routing metadata. Provider and HTTP credentials stay out of the plan.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    provider_instances: HashMap<String, Instance>,
    usage_limit_sources: HashMap<String, Instance>,
}
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Instance {
    driver: String,
    display_name: String,
    enabled: Option<bool>,
    usage_access: Option<String>,
}
impl Instance {
    fn enabled(&self) -> bool {
        self.enabled != Some(false) && self.usage_access.as_deref() != Some("denied")
    }
}

fn project(
    limits: &Value,
    tokens: Option<&Value>,
    settings: Option<&Settings>,
    previous: &plan::Plan,
    today: i64,
    used: bool,
) -> Option<(Report, Vec<Meter>)> {
    let accounts = limits["accounts"].as_array()?;
    let sources = limits["quotaSources"].as_array()?;
    let mut days = tokens.and_then(|t| daily(t, today));
    let mut report = Report {
        used,
        tokens_at: if days.is_some() {
            timestamp(&tokens?["readAt"])
        } else {
            previous.report.as_ref().map_or(0., |p| p.tokens_at)
        },
        ..Default::default()
    };
    let mut meters = Vec::new();
    for account in accounts {
        let Some(driver) = account["driver"].as_str() else {
            continue;
        };
        let key = account["id"]
            .as_str()
            .and_then(|id| id.split_once(':'))
            .map_or(driver, |(_, key)| key);
        let instance = settings.and_then(|s| s.provider_instances.get(key));
        if instance.is_some_and(|i| !i.enabled()) {
            continue;
        }
        let id = provider(key);
        let mut meter = Meter {
            id: id.into(),
            name: text(account, "displayName"),
            nation: match provider(driver) {
                "codex" => "OpenAI",
                "claude" => "Anthropic",
                "antigravity" => "Alphabet",
                _ => "",
            }
            .into(),
            at: timestamp(&account["limits"]["checkedAt"]),
            windows: account["limits"]["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(window)
                .collect(),
            ..Default::default()
        };
        if let Some(map) = &mut days {
            // Attribute a driver bucket at most once. Multiple instances share its history.
            if let Some(values) = map.remove(id).or_else(|| map.remove(provider(driver))) {
                (meter.usd, meter.tokens) = values;
            }
        } else if let Some(old) = previous.meters.iter().find(|m| m.id == id) {
            meter.tokens.clone_from(&old.tokens);
            meter.usd.clone_from(&old.usd);
        }
        meters.push(meter);
    }
    // Token-only drivers may have no subscription card. Respect instance removal
    // even if its provider still appears in historical buckets.
    if let Some(s) = settings {
        let mut instances: Vec<_> = s
            .provider_instances
            .iter()
            .filter(|(_, v)| v.enabled())
            .collect();
        instances.sort_by_key(|(key, _)| *key);
        for (key, inst) in instances {
            let id = provider(key);
            if meters.iter().any(|m| m.id == id) {
                continue;
            }
            let values = match &mut days {
                Some(map) => map
                    .remove(id)
                    .or_else(|| map.remove(provider(&inst.driver))),
                None => previous
                    .meters
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| (m.usd.clone(), m.tokens.clone())),
            };
            if let Some((usd, tokens)) = values {
                let name = if inst.display_name.is_empty() {
                    key.clone()
                } else {
                    inst.display_name.clone()
                };
                meters.push(Meter {
                    id: id.into(),
                    name,
                    usd,
                    tokens,
                    ..Default::default()
                });
            }
        }
    }
    for src in sources {
        let source = text(src, "id");
        if settings
            .and_then(|s| s.usage_limit_sources.get(&source))
            .is_some_and(|v| !v.enabled())
        {
            continue;
        }
        for group in src["accounts"].as_array().into_iter().flatten() {
            let entries = group["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| Some((text(v, "label"), percent(v)?)))
                .collect::<Vec<_>>();
            if !entries.is_empty() {
                report.groups.push(Group {
                    source: source.clone(),
                    title: text(src, "label"),
                    account: text(group, "label"),
                    at: timestamp(&src["checkedAt"]),
                    entries,
                    stale: false,
                });
            }
        }
    }
    // A successful empty report removes feeds. A named failure can retain only
    // a still-enabled source, marked stale and bounded to one day.
    if let Some(prev) = &previous.report {
        for group in &prev.groups {
            let failed = limits["notices"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|s| s.starts_with(&format!("{}:", group.title)));
            if failed
                && settings
                    .and_then(|s| s.usage_limit_sources.get(&group.source))
                    .is_some_and(Instance::enabled)
                && !sources.iter().any(|s| s["id"] == group.source)
                && timestamp(&limits["readAt"]) - group.at < 86400.
            {
                report.groups.push(Group {
                    stale: true,
                    ..group.clone()
                });
            }
        }
    }
    Some((report, meters))
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn base() -> std::path::PathBuf {
    std::env::var_os("T3CODE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| cfg::home().join(".t3"))
}

pub fn collect(previous: &plan::Plan, now: f64) -> Option<(Report, Vec<Meter>)> {
    let base = base();
    let cli = base.join("bin/t3.cmd");
    let cli = if cli.is_file() {
        cli
    } else {
        cfg::home().join(".t3/bin/t3.cmd")
    };
    let cli = cli.to_str()?.to_owned();
    let data = base.join("userdata");
    let settings: Option<Settings> = read(&data.join("settings.json"));
    let used = read::<Value>(&data.join("client-settings.json"))
        .and_then(|v| v["usageLimitsShowUsed"].as_bool())
        .unwrap_or(false);
    let run = |args: &[&str]| -> Option<Value> {
        let cmd: Vec<_> = [cli.clone(), "usage".into()]
            .into_iter()
            .chain(args.iter().map(|a| a.to_string()))
            .collect();
        serde_json::from_slice(&plan::timed_output(
            &cmd,
            std::time::Duration::from_secs(30),
        )?)
        .ok()
    };
    let today = (now as i64).div_euclid(86400);
    let (y, m, d) = cfg::civil(today - 27);
    let limits = run(&["limits"])?;
    let tokens = run(&["tokens", "--since", &format!("{y:04}-{m:02}-{d:02}")]);
    project(
        &limits,
        tokens.as_ref(),
        settings.as_ref(),
        previous,
        today,
        used,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_windows_and_daily_counts_follow_t3() {
        let limits = json!({"accounts":[{"id":"env:opencode","driver":"opencode","displayName":"OpenCode",
          "email":"secret@example.invalid","limits":{"checkedAt":"2026-04-01T00:00:00.000Z","windows":[
            {"label":"Go session","windowDurationMins":300,"usedPercent":0},
            {"label":"Go weekly","kind":"weekly","remainingPercent":34},
            {"label":"Go monthly","kind":"monthly","usedPercent":33,"resetsAt":"2026-04-30T00:00:00Z"}]}}],
            "quotaSources":[]});
        let tokens = json!({"buckets":[{"day":"2026-04-01","provider":"opencode","totals":{
            "uncachedInputTokens":1,"cachedInputTokens":2,"cacheCreationTokens":3,
            "outputTokens":4,"reasoningTokens":2},"costUsd":0.5},
            {"day":"2026-03-04","provider":"opencode","costUsd":12},
            {"day":"2026-04-01","provider":"pi","totals":{"outputTokens":42}}]});
        let settings: Settings = serde_json::from_value(json!({"providerInstances":{
            "custom":{"driver":"pi","displayName":"Long Haul","enabled":true}}}))
        .unwrap();
        let day = cfg::days_from_civil(2026, 4, 1);
        let (_, m) = project(
            &limits,
            Some(&tokens),
            Some(&settings),
            &plan::Plan::default(),
            day,
            false,
        )
        .unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(
            m[0].windows
                .iter()
                .map(|w| (w.hours, w.used))
                .collect::<Vec<_>>(),
            [(5., 0.), (168., 66.), (720., 33.)]
        );
        assert_eq!(m[0].tokens[27], 10.);
        assert_eq!(m[0].usd.iter().sum::<f64>(), 0.5);
        assert_eq!(m[1].name, "Long Haul");
        assert_eq!(m[1].tokens[27], 42.);
        assert!(!serde_json::to_string(&m).unwrap().contains("secret"));
    }

    #[test]
    fn unknown_feeds_refresh_and_removed_sources_do_not_linger() {
        let mut data = json!({"accounts":[{"id":"env:new","driver":"future","displayName":"Example",
          "limits":{"windows":[{"label":"New","usedPercent":50}]}}],
          "quotaSources":[{"id":"custom","label":"Savings","checkedAt":"2026-04-01T00:00:00Z",
          "accounts":[{"label":"Reads","windows":[{"label":"3x","usedPercent":33}]}]}]});
        let mut settings: Settings =
            serde_json::from_value(json!({"usageLimitSources":{"custom":{"enabled":true}}}))
                .unwrap();
        let (report, meters) = project(
            &data,
            None,
            Some(&settings),
            &plan::Plan::default(),
            0,
            false,
        )
        .unwrap();
        assert_eq!(report.groups[0].entries[0], ("3x".to_string(), 33.));
        assert_eq!(meters[0].id, "new");
        let past = plan::Plan {
            report: Some(report),
            meters,
            ..Default::default()
        };
        data = json!({"accounts":[],"quotaSources":[],"readAt":"2026-04-01T00:05:00Z","notices":["Savings: unavailable"]});
        let (r, m) = project(&data, None, Some(&settings), &past, 0, true).unwrap();
        assert!(r.groups[0].stale && m.is_empty());
        settings.usage_limit_sources.clear();
        assert!(project(&data, None, Some(&settings), &past, 0, false)
            .unwrap()
            .0
            .groups
            .is_empty());
        assert!(project(&json!({}), None, None, &past, 0, false).is_none());
    }
}
