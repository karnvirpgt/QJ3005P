# QJE QJ3005P Control

Windows desktop app for the QJE QJ3005P (30 V / 5 A programmable DC bench power supply) over USB serial. Written in Rust with `egui`/`eframe` and `serialport` (a port of the original Python/Tkinter app).

- `src/psu.rs` — serial driver (`serialport`, 9600 8N1, ASCII protocol with literal `\n` terminator).
- `src/worker.rs` — background worker owning the serial port: polls readings and executes UI commands.
- `src/app.rs` — egui GUI: live voltage / current / power, CV/CC mode, output state, setpoint entry, output toggle.
- `src/main.rs` — CLI entry point (`--port`, `--selftest`).

## Requirements

- Rust toolchain (stable; edition 2021)
- QJE QJ3005P connected via USB (CP210x driver; auto-detects `COM9` or the first port)

## Usage

```bash
cargo run --release                # launch GUI (auto-picks COM9)
cargo run --release -- --port COM3 # explicit port
cargo run --release -- --selftest  # read-only connectivity check
cargo test                         # unit tests (no hardware needed)
cargo build --release              # binary at target/release/qj3005p.exe
```

## Protocol notes

Commands: `*IDN?`, `VOUT1?`, `IOUT1?`, `STATUS?`, `VSET1:xx.xx`, `ISET1:x.xxx`, `OUTPUT0`, `OUTPUT1`.
Terminator is the two characters `\` + `n` (not CR/LF). While the serial port is open, the front-panel keys are locked by the firmware; close the port (or power-cycle) to regain them.

Protocol cross-checked against [techrabbit58/QL3005P](https://github.com/techrabbit58/QL3005P) (MIT) and [Misery7100/QJE-Power-Supply-Control](https://github.com/Misery7100/QJE-Power-Supply-Control) (MIT).
