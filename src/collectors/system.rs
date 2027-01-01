use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub const CPU_HISTORY_LEN: usize = 30;

#[derive(Clone, Default)]
pub struct ProcessSnapshot {
    pub name: String,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub cpu_percent: f32,
    pub cpu_history: VecDeque<f32>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub top_cpu: Vec<ProcessSnapshot>,
    pub top_ram: Vec<ProcessSnapshot>,
}

fn rank_processes(
    processes: impl IntoIterator<Item = ProcessSnapshot>,
) -> (Vec<ProcessSnapshot>, Vec<ProcessSnapshot>) {
    let mut groups: HashMap<String, ProcessSnapshot> = HashMap::new();
    for process in processes {
        let group = groups
            .entry(process.name.clone())
            .or_insert_with(|| ProcessSnapshot {
                name: process.name,
                ..Default::default()
            });
        group.cpu_percent += process.cpu_percent;
        group.memory_bytes = group.memory_bytes.saturating_add(process.memory_bytes);
    }
    let mut top_ram: Vec<_> = groups.into_values().collect();
    let mut top_cpu = top_ram.clone();
    top_ram.sort_by(|a, b| {
        b.memory_bytes
            .cmp(&a.memory_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });
    top_ram.truncate(5);
    top_cpu.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then_with(|| a.name.cmp(&b.name))
    });
    top_cpu.truncate(5);
    (top_cpu, top_ram)
}

pub fn spawn(
    refresh_interval_ms: Arc<AtomicU64>,
    process_view_active: Arc<AtomicBool>,
) -> mpsc::Receiver<Snapshot> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut system = System::new();
        let mut cpu_history = VecDeque::with_capacity(CPU_HISTORY_LEN);
        let mut top_cpu = Vec::new();
        let mut top_ram = Vec::new();
        let mut last_process_refresh: Option<Instant> = None;
        let mut last_system_refresh: Option<Instant> = None;
        let mut cpu_percent = 0.0;
        let mut ram_used_bytes = 0;
        let mut ram_total_bytes = 0;
        loop {
            let interval = Duration::from_millis(refresh_interval_ms.load(Ordering::Relaxed));
            let system_due = last_system_refresh.is_none_or(|last| last.elapsed() >= interval);
            let process_view = process_view_active.load(Ordering::Relaxed);
            let processes_due = process_view
                && last_process_refresh.is_none_or(|last| last.elapsed() >= Duration::from_secs(2));
            let processes_closed = !process_view && last_process_refresh.take().is_some();
            if processes_closed {
                top_cpu.clear();
                top_ram.clear();
            }
            if system_due {
                system.refresh_cpu_usage();
                system.refresh_memory();
                cpu_percent = system.global_cpu_usage().clamp(0.0, 100.0);
                ram_used_bytes = system.used_memory();
                ram_total_bytes = system.total_memory();
                if cpu_history.len() == CPU_HISTORY_LEN {
                    cpu_history.pop_front();
                }
                cpu_history.push_back(cpu_percent);
                last_system_refresh = Some(Instant::now());
            }
            if processes_due {
                system.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    ProcessRefreshKind::nothing()
                        .with_cpu()
                        .with_memory()
                        .with_exe(UpdateKind::OnlyIfNotSet),
                );
                let cores = system.cpus().len().max(1) as f32;
                let processes: Vec<_> = system
                    .processes()
                    .values()
                    .filter(|process| process.thread_kind().is_none())
                    .map(|process| ProcessSnapshot {
                        name: process
                            .exe()
                            .and_then(|path| path.file_name())
                            .unwrap_or_else(|| process.name())
                            .to_string_lossy()
                            .into_owned(),
                        cpu_percent: (process.cpu_usage() / cores).clamp(0.0, 100.0),
                        memory_bytes: process.memory(),
                    })
                    .collect();
                (top_cpu, top_ram) = rank_processes(processes);
                last_process_refresh = Some(Instant::now());
            }
            if system_due || processes_due || processes_closed {
                let snapshot = Snapshot {
                    cpu_percent,
                    cpu_history: cpu_history.clone(),
                    ram_used_bytes,
                    ram_total_bytes,
                    top_cpu: top_cpu.clone(),
                    top_ram: top_ram.clone(),
                };
                if sender.send(snapshot).is_err() {
                    break;
                }
            }
            let until_system = interval.saturating_sub(last_system_refresh.unwrap().elapsed());
            let until_processes = last_process_refresh
                .filter(|_| process_view)
                .map(|last| Duration::from_secs(2).saturating_sub(last.elapsed()))
                .unwrap_or(interval);
            thread::sleep(
                until_system
                    .min(until_processes)
                    .min(Duration::from_secs(1)),
            );
        }
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_names_before_ranking_both_metrics() {
        let mut processes: Vec<_> = (0..6)
            .map(|index| ProcessSnapshot {
                name: format!("other-{index}"),
                cpu_percent: 5.0,
                memory_bytes: 100,
            })
            .collect();
        processes.extend([
            ProcessSnapshot {
                name: "chrome".into(),
                cpu_percent: 4.0,
                memory_bytes: 500,
            },
            ProcessSnapshot {
                name: "chrome".into(),
                cpu_percent: 4.0,
                memory_bytes: 500,
            },
        ]);
        let (cpu, ram) = rank_processes(processes);
        assert_eq!(cpu.len(), 5);
        assert_eq!(ram.len(), 5);
        assert_eq!(cpu[0].name, "chrome");
        assert_eq!(cpu[0].cpu_percent, 8.0);
        assert_eq!(ram[0].name, "chrome");
        assert_eq!(ram[0].memory_bytes, 1000);
        assert_eq!(
            cpu.iter()
                .filter(|process| process.name == "chrome")
                .count(),
            1
        );
    }
}
