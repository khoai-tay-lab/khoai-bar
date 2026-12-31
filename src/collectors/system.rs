use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;
use sysinfo::System;

#[derive(Clone, Copy, Default)]
pub struct Snapshot {
    pub cpu_percent: f32,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
}

pub fn spawn(refresh_interval_ms: Arc<AtomicU64>) -> mpsc::Receiver<Snapshot> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut system = System::new();
        loop {
            system.refresh_cpu_usage();
            system.refresh_memory();
            let snapshot = Snapshot {
                cpu_percent: system.global_cpu_usage(),
                ram_used_bytes: system.used_memory(),
                ram_total_bytes: system.total_memory(),
            };
            if sender.send(snapshot).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(
                refresh_interval_ms.load(Ordering::Relaxed),
            ));
        }
    });
    receiver
}
