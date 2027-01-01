use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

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

pub fn spawn(refresh_interval_ms: Arc<AtomicU64>) -> mpsc::Receiver<Snapshot> {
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
            let processes_due =
                last_process_refresh.is_none_or(|last| last.elapsed() >= Duration::from_secs(2));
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
                    ProcessRefreshKind::nothing().with_cpu().with_memory(),
                );
                let cores = system.cpus().len().max(1) as f32;
                let processes: Vec<_> = system
                    .processes()
                    .values()
                    .map(|process| ProcessSnapshot {
                        name: process.name().to_string_lossy().into_owned(),
                        cpu_percent: (process.cpu_usage() / cores).clamp(0.0, 100.0),
                        memory_bytes: process.memory(),
                    })
                    .collect();
                top_cpu = processes.clone();
                top_cpu.sort_by(|a, b| {
                    b.cpu_percent
                        .total_cmp(&a.cpu_percent)
                        .then_with(|| a.name.cmp(&b.name))
                });
                top_cpu.truncate(5);
                top_ram = processes;
                top_ram.sort_by(|a, b| {
                    b.memory_bytes
                        .cmp(&a.memory_bytes)
                        .then_with(|| a.name.cmp(&b.name))
                });
                top_ram.truncate(5);
                last_process_refresh = Some(Instant::now());
            }
            if system_due || processes_due {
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
            let until_processes =
                Duration::from_secs(2).saturating_sub(last_process_refresh.unwrap().elapsed());
            thread::sleep(until_system.min(until_processes));
        }
    });
    receiver
}
