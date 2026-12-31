//! Read-only host inventory. Never probe an endpoint or collect command lines.
mod docker;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Service {
    pub name: String,
    #[serde(flatten)]
    pub target: Target,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Port(u16),
    Process(String),
    Task(String),
    Container(String),
}

impl Service {
    pub fn desktop() -> Self {
        Self {
            name: "AcidRain".into(),
            target: Target::Process("acidrain".into()),
        }
    }
}
#[derive(Clone, Default)]
pub struct Process {
    pub name: String,
    pub parent: u32,
    pub started: u64,
    pub cpu_ticks: u64,
    pub io: u64,
    pub ram: u64,
    pub cpu: Option<f32>,
    pub rate: Option<f32>,
}
#[derive(Default)]
pub struct Listeners {
    pub ports: HashMap<u16, Vec<u32>>,
    pub incomplete: bool,
}
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub cpu: Option<f32>,
    pub ram: u64,
    pub rate: Option<f32>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Live(Usage),
    Offline,
    Unknown,
}
pub struct Row {
    pub service: Service,
    pub status: Status,
}

type Processes = HashMap<u32, Process>;
type Tasks = HashMap<String, Vec<u32>>;

fn tasks() -> windows::core::Result<Tasks> {
    use windows::Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT};
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = (|| {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            let list = service.GetRunningTasks(1)?;
            let mut active = Tasks::new();
            for i in 1..=list.Count()? {
                let task = list.get_Item(&VARIANT::from(i))?;
                let name = task
                    .Path()?
                    .to_string()
                    .trim_start_matches('\\')
                    .to_lowercase();
                active.entry(name).or_default().push(task.EnginePID()?);
            }
            Ok(active)
        })();
        CoUninitialize();
        result
    }
}

fn host(target: &Target, procs: &Processes, ports: &Listeners, tasks: Option<&Tasks>) -> Status {
    let mut ids: HashSet<u32> = match target {
        Target::Port(port) => match ports.ports.get(port) {
            Some(pids) => pids.iter().copied().collect(),
            None if ports.incomplete => return Status::Unknown,
            None => return Status::Offline,
        },
        Target::Process(name) => {
            let name = name.to_ascii_lowercase();
            let name = name.strip_suffix(".exe").unwrap_or(&name);
            procs
                .iter()
                .filter_map(|(&pid, p)| p.name.eq_ignore_ascii_case(name).then_some(pid))
                .collect()
        }
        Target::Task(name) => {
            let Some(tasks) = tasks else {
                return Status::Unknown;
            };
            let key = name.trim_start_matches('\\').to_lowercase();
            let Some(pids) = tasks.get(&key) else {
                return Status::Offline;
            };
            pids.iter().copied().collect()
        }
        Target::Container(_) => unreachable!(),
    };
    if ids.is_empty() {
        return Status::Offline;
    }
    if ids.iter().any(|pid| !procs.contains_key(pid)) {
        return Status::Unknown;
    }
    // A task often launches a wrapper and one or more workers. Reject stale
    // parent IDs that now belong to a younger, unrelated process.
    if matches!(target, Target::Task(_)) {
        loop {
            let before = ids.len();
            for (&pid, p) in procs {
                if ids.contains(&p.parent) && procs[&p.parent].started <= p.started {
                    ids.insert(pid);
                }
            }
            if before == ids.len() {
                break;
            }
        }
    }
    let values = ids.iter().map(|id| &procs[id]);
    Status::Live(Usage {
        cpu: values.clone().map(|p| p.cpu).sum(),
        ram: values.clone().map(|p| p.ram).sum(),
        rate: values.map(|p| p.rate).sum(),
    })
}

#[derive(Default)]
struct Sample {
    rows: Vec<Row>,
    docker: docker::Counters,
}

/// Scheduler RPC and Docker pipe reads never run on the render thread. Only
/// one sample can be in flight, even if a local engine stops responding.
#[derive(Default)]
pub struct Monitor {
    pub rows: Vec<Row>,
    pub page: usize,
    pending: Option<(Instant, std::thread::JoinHandle<Sample>)>,
    docker: docker::Counters,
}

impl Monitor {
    pub fn poll(&mut self, watch: &[Service]) {
        if self.pending.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (_, handle) = self.pending.take().unwrap();
            let result = handle.join().unwrap_or_default();
            self.rows = result.rows;
            self.docker = result.docker;
        }
        if self.rows.iter().map(|r| &r.service).ne(watch) {
            self.page = 0;
            self.rows = watch
                .iter()
                .cloned()
                .map(|service| Row {
                    service,
                    status: Status::Unknown,
                })
                .collect();
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|(start, _)| start.elapsed() > Duration::from_secs(12))
        {
            for row in &mut self.rows {
                row.status = Status::Unknown;
            }
        }
    }
    pub fn sample(
        &mut self,
        watch: &[Service],
        procs: &Processes,
        ports: Listeners,
        threads: usize,
    ) {
        if watch.is_empty() || self.pending.is_some() {
            return;
        }
        let watch = watch.to_vec();
        let procs = procs.clone();
        let prior = std::mem::take(&mut self.docker);
        let start = Instant::now();
        if let Ok(handle) = std::thread::Builder::new()
            .name("services".into())
            .spawn(move || {
                let mut sample = Sample::default();
                let active = if watch.iter().any(|s| matches!(s.target, Target::Task(_))) {
                    tasks().ok()
                } else {
                    None
                };
                for service in watch {
                    let status = match &service.target {
                        Target::Container(name) => {
                            docker::read(name, &prior, &mut sample.docker, threads)
                        }
                        target => host(target, &procs, &ports, active.as_ref()),
                    };
                    sample.rows.push(Row { service, status });
                }
                sample
            })
        {
            self.pending = Some((start, handle));
        }
    }
}

pub fn demo() -> Vec<Row> {
    use Target::*;
    [
        ("Local API", Port(8080)),
        ("Build worker", Task("build".into())),
        ("Media server", Port(8096)),
        ("Database", Container("db".into())),
        ("Model host", Process("inference".into())),
        ("Overlay", Port(8000)),
        ("Renderer", Container("renderer".into())),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, target))| Row {
        service: Service {
            name: name.into(),
            target,
        },
        status: if i == 2 || i == 6 {
            Status::Offline
        } else {
            Status::Live(Usage {
                cpu: Some([0.2, 8.3, 0., 1.6, 17.3, 0.6, 0.][i]),
                ram: [87, 450, 0, 1828, 6116, 62, 0][i] * 1048576,
                rate: Some(31870. * (i * i) as f32),
            })
        },
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn processes() -> Processes {
        [(1, 0, 2), (2, 1, 3), (3, 2, 3), (4, 1, 1)]
            .into_iter()
            .map(|(pid, parent, started)| {
                (
                    pid,
                    Process {
                        name: "python".into(),
                        parent,
                        started,
                        ram: 1024,
                        cpu: Some(0.5),
                        rate: Some(200.),
                        ..Default::default()
                    },
                )
            })
            .collect()
    }

    #[test]
    fn listeners_deduplicate_owners_and_keep_other_python_jobs_separate() {
        let procs = processes();
        let mut ports = Listeners::default();
        let endpoint = Target::Port(8080);
        assert_eq!(host(&endpoint, &procs, &ports, None), Status::Offline);
        ports.incomplete = true;
        assert_eq!(host(&endpoint, &procs, &ports, None), Status::Unknown);
        ports.ports.insert(8080, vec![2, 2]);
        assert_eq!(
            host(&endpoint, &procs, &ports, None),
            Status::Live(Usage {
                cpu: Some(0.5),
                ram: 1024,
                rate: Some(200.)
            })
        );
        assert_eq!(
            host(&Target::Process("PYTHON.exe".into()), &procs, &ports, None),
            Status::Live(Usage {
                cpu: Some(2.),
                ram: 4096,
                rate: Some(800.)
            })
        );
    }
    #[test]
    fn tasks_follow_workers_but_reject_reused_parent_ids() {
        let mut procs = processes();
        let ports = Listeners::default();
        let task = Target::Task("\\Worker".into());
        assert_eq!(host(&task, &procs, &ports, None), Status::Unknown);
        assert_eq!(
            host(&task, &procs, &ports, Some(&Tasks::new())),
            Status::Offline
        );
        let active = Tasks::from([("worker".into(), vec![1])]);
        assert_eq!(
            host(&task, &procs, &ports, Some(&active)),
            Status::Live(Usage {
                cpu: Some(1.5),
                ram: 3072,
                rate: Some(600.)
            })
        );
        procs.get_mut(&2).unwrap().cpu = None;
        assert_eq!(
            host(&task, &procs, &ports, Some(&active)),
            Status::Live(Usage {
                cpu: None,
                ram: 3072,
                rate: Some(600.)
            })
        );
    }
    #[test]
    fn config_reload_does_not_relabel_old_samples() {
        let mut m = Monitor {
            rows: demo(),
            page: 2,
            ..Default::default()
        };
        let item: Service = serde_json::from_str(r#"{"name":"New API","port":8080}"#).unwrap();
        assert_eq!(item.target, Target::Port(8080));
        m.poll(&[item]);
        assert_eq!(m.page, 0);
        assert_eq!(m.rows[0].status, Status::Unknown);
    }
}
