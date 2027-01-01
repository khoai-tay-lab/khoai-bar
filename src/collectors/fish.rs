use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, Signal, System, UpdateKind};

pub enum Request {
    Toggle(String),
    SetCommand(String),
    SetEnabled(bool),
}

pub fn spawn(command: String, enabled: bool) -> (Receiver<bool>, Sender<Request>) {
    let (state_tx, state_rx) = mpsc::channel();
    let (request_tx, request_rx) = mpsc::channel();
    thread::spawn(move || {
        let mut system = System::new();
        let mut command = command;
        let mut enabled = enabled;
        let mut child = None::<std::process::Child>;
        let mut last_sent = None;
        loop {
            if child
                .as_mut()
                .is_some_and(|process| process.try_wait().ok().flatten().is_some())
            {
                child = None;
            }
            if enabled {
                refresh(&mut system);
            }
            let mut running = enabled && is_running(&system, &command);
            if last_sent != Some(running) {
                if state_tx.send(running).is_err() {
                    break;
                }
                last_sent = Some(running);
            }
            match request_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(Request::Toggle(next_command)) => {
                    command = next_command;
                    refresh(&mut system);
                    running = is_running(&system, &command);
                    if running {
                        stop(&system, &command);
                    } else {
                        let mut process = Command::new(&command);
                        process
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null());
                        unsafe {
                            process.pre_exec(|| {
                                if libc::setsid() < 0 {
                                    Err(std::io::Error::last_os_error())
                                } else {
                                    Ok(())
                                }
                            });
                        }
                        child = process.spawn().ok();
                    }
                }
                Ok(Request::SetCommand(next_command)) => command = next_command,
                Ok(Request::SetEnabled(next_enabled)) => enabled = next_enabled,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    });
    (state_rx, request_tx)
}

fn refresh(system: &mut System) {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_user(UpdateKind::OnlyIfNotSet),
    );
}

fn process_name(command: &str) -> Option<&OsStr> {
    Path::new(command).file_name()
}

fn is_running(system: &System, command: &str) -> bool {
    let user = sysinfo::Uid::try_from(unsafe { libc::geteuid() } as usize).ok();
    process_name(command).is_some_and(|name| {
        system.processes().values().any(|process| {
            process.name() == name
                && process.user_id() == user.as_ref()
                && process.status() != ProcessStatus::Zombie
        })
    })
}

fn stop(system: &System, command: &str) {
    let user = sysinfo::Uid::try_from(unsafe { libc::geteuid() } as usize).ok();
    if let Some(name) = process_name(command) {
        for process in system.processes().values().filter(|process| {
            process.name() == name
                && process.user_id() == user.as_ref()
                && process.status() != ProcessStatus::Zombie
        }) {
            let _ = process.kill_with(Signal::Term);
        }
    }
}
