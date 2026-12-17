//! QJE QJ3005P bench power supply control app (Rust + egui + serialport, Windows).

mod app;
mod psu;
mod worker;

use std::process::ExitCode;

use psu::Qj3005p;

const USAGE: &str = "usage: qj3005p [-h] [--port PORT] [--selftest]";

struct Args {
    port: Option<String>,
    selftest: bool,
    help: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        port: None,
        selftest: false,
        help: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => args.help = true,
            "--selftest" => args.selftest = true,
            "--port" => {
                let value = it.next().ok_or("argument --port: expected one argument")?;
                args.port = Some(value);
            }
            other => {
                if let Some(value) = other.strip_prefix("--port=") {
                    args.port = Some(value.to_string());
                } else {
                    return Err(format!("unrecognized arguments: {other}"));
                }
            }
        }
    }
    Ok(args)
}

fn list_port_names() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default()
}

fn default_port() -> String {
    let devices = list_port_names();
    if devices.iter().any(|d| d == "COM9") {
        "COM9".to_string()
    } else {
        devices.first().cloned().unwrap_or_else(|| "COM9".to_string())
    }
}

/// Read-only connectivity check (does not change any setpoint/output).
fn selftest(port: &str) -> ExitCode {
    let psu = Qj3005p::new(port);
    let result = (|| -> Result<(), psu::PsuError> {
        psu.open()?;
        let ident = psu.ident()?;
        let v = psu.read_voltage()?;
        let i = psu.read_current()?;
        let (mode, on) = psu.status()?;
        println!(
            "port={port} idn={ident} voltage={v:.2}V current={i:.3}A power={:.2}W mode={mode} output={}",
            v * i,
            if on { "ON" } else { "OFF" }
        );
        Ok(())
    })();
    psu.close();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(exc) => {
            println!("FAIL PsuError: {exc}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(msg) => {
            eprintln!("{USAGE}\n{}: error: {msg}", std::env::args().next().unwrap_or_default());
            return ExitCode::from(2);
        }
    };
    if args.help {
        println!(
            "{USAGE}\n\nQJE QJ3005P control app\n\noptions:\n  -h, --help     show this help message and exit\n  --port PORT    serial port (default COM9 or first found)\n  --selftest     read-only check, no GUI"
        );
        return ExitCode::SUCCESS;
    }

    let port = args.port.unwrap_or_else(default_port);
    if args.selftest {
        return selftest(&port);
    }

    println!("starting GUI on {port}");
    match app::run(port) {
        Ok(()) => {
            println!("mainloop returned");
            ExitCode::SUCCESS
        }
        Err(exc) => {
            eprintln!("GUI error: {exc}");
            ExitCode::FAILURE
        }
    }
}
