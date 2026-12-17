//! Background worker that owns the serial port: polls readings and executes UI commands.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::psu::{PsuError, Qj3005p};

const POLL_INTERVAL: Duration = Duration::from_millis(350);
const JOIN_TIMEOUT: Duration = Duration::from_millis(1500);

pub enum Command {
    Apply(f64, f64),
    Output(bool),
}

#[derive(Clone, Debug)]
pub struct SharedState {
    pub connected: bool,
    pub ident: String,
    pub voltage: Option<f64>,
    pub current: Option<f64>,
    pub mode: String,
    pub output: Option<bool>,
    pub message: String,
    pub error: bool,
}

impl SharedState {
    fn new(port: &str) -> Self {
        Self {
            connected: false,
            ident: String::new(),
            voltage: None,
            current: None,
            mode: String::new(),
            output: None,
            message: format!("Connecting to {port}..."),
            error: false,
        }
    }
}

fn update(state: &Arc<Mutex<SharedState>>, f: impl FnOnce(&mut SharedState)) {
    if let Ok(mut guard) = state.lock() {
        f(&mut guard);
    }
}

fn poll(psu: &Qj3005p) -> Result<(f64, f64, String, bool), PsuError> {
    let v = psu.read_voltage()?;
    let i = psu.read_current()?;
    let (mode, out) = psu.status()?;
    Ok((v, i, mode, out))
}

fn apply_poll(state: &Arc<Mutex<SharedState>>, psu: &Qj3005p) {
    match poll(psu) {
        Ok((v, i, mode, out)) => update(state, |s| {
            s.voltage = Some(v);
            s.current = Some(i);
            s.mode = mode;
            s.output = Some(out);
            s.error = false;
        }),
        Err(exc) => update(state, |s| {
            s.message = exc.to_string();
            s.error = true;
        }),
    }
}

fn run_command(state: &Arc<Mutex<SharedState>>, psu: &Qj3005p, cmd: Command) {
    let result = match cmd {
        Command::Apply(v, a) => psu.set(v, a).map(|_| {
            format!("Setpoints applied: {v:.2} V / {a:.3} A")
        }),
        Command::Output(on) => psu.output(on).map(|_| {
            format!("Output {}", if on { "enabled" } else { "disabled" })
        }),
    };
    match result {
        Ok(message) => {
            update(state, |s| s.message = message);
            apply_poll(state, psu);
        }
        Err(exc) => update(state, |s| {
            s.message = exc.to_string();
            s.error = true;
        }),
    }
}

fn run(
    port: String,
    rx: Receiver<Command>,
    state: Arc<Mutex<SharedState>>,
    stop: Arc<AtomicBool>,
) {
    let psu = Qj3005p::new(port.clone());

    let connect_result = (|| -> Result<(), PsuError> {
        psu.open()?;
        let ident = psu.ident()?;
        update(&state, |s| {
            s.connected = true;
            s.ident = ident.clone();
            s.message = format!("Connected {port} — {ident}");
            s.error = false;
        });

        while !stop.load(Ordering::SeqCst) {
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(cmd) => {
                    run_command(&state, &psu, cmd);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            match poll(&psu) {
                Ok((v, i, mode, out)) => update(&state, |s| {
                    s.voltage = Some(v);
                    s.current = Some(i);
                    s.mode = mode;
                    s.output = Some(out);
                    s.error = false;
                }),
                Err(PsuError::Protocol(msg)) => update(&state, |s| {
                    s.message = msg;
                    s.error = true;
                }),
                Err(PsuError::Io(msg)) => {
                    update(&state, |s| {
                        s.connected = false;
                        s.message = msg;
                        s.error = true;
                    });
                    break;
                }
            }
        }
        Ok(())
    })();

    if let Err(exc) = connect_result {
        update(&state, |s| {
            s.connected = false;
            s.message = exc.to_string();
            s.error = true;
        });
    }

    psu.close();
    update(&state, |s| s.connected = false);
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    tx: Sender<Command>,
    state: Arc<Mutex<SharedState>>,
    done: Receiver<()>,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn spawn(port: String) -> Self {
        let state = Arc::new(Mutex::new(SharedState::new(&port)));
        let (tx, rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));

        let thread_state = Arc::clone(&state);
        let thread_stop = Arc::clone(&stop);
        let join = thread::spawn(move || {
            run(port, rx, thread_state, thread_stop);
            let _ = done_tx.send(());
        });

        Self {
            stop,
            tx,
            state,
            done: done_rx,
            join: Some(join),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Signal the worker to stop and wait up to 1.5 s for it to finish.
    pub fn shutdown(mut self) {
        self.stop();
        if self.done.recv_timeout(JOIN_TIMEOUT).is_ok() {
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }

    pub fn submit(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    pub fn snapshot(&self) -> SharedState {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| SharedState::new(""))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}
