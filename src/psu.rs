//! QJE QJ3005P serial driver.
//!
//! Protocol per techrabbit58/QL3005P and Misery7100/QJE-Power-Supply-Control:
//! 9600 8N1, ASCII commands, terminator is a literal backslash-n (NOT CR/LF).
//! Tested against QJE3005PV1.0 hardware.

use std::fmt;
use std::io;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serialport::{ClearBuffer, DataBits, FlowControl, Parity, SerialPort, StopBits};

pub const MAX_VOLTAGE: f64 = 30.0;
pub const MAX_CURRENT: f64 = 5.0;
pub const BAUDRATE: u32 = 9600;
/// Device quirk: literal '\' + 'n', not CR/LF.
const END: &str = "\\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PsuError {
    /// Serial protocol / parse error. The port is still usable.
    Protocol(String),
    /// Underlying I/O error. The connection should be considered dead.
    Io(String),
}

impl fmt::Display for PsuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PsuError::Protocol(msg) | PsuError::Io(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for PsuError {}

/// Clamp to `[0, limit]`, matching Python's `min(limit, max(0.0, value))`.
pub fn clamp(value: f64, limit: f64) -> f64 {
    value.max(0.0).min(limit)
}

fn vset_command(volts: f64) -> String {
    format!("VSET1:{:05.2}", clamp(volts, MAX_VOLTAGE))
}

fn iset_command(amps: f64) -> String {
    format!("ISET1:{:05.3}", clamp(amps, MAX_CURRENT))
}

fn parse_status(reply: &str) -> Result<(String, bool), PsuError> {
    let bytes = reply.as_bytes();
    if bytes.len() < 2 || !matches!(bytes[0], b'0' | b'1') || !matches!(bytes[1], b'0' | b'1') {
        return Err(PsuError::Protocol(format!(
            "unexpected STATUS? reply '{}'",
            reply
        )));
    }
    Ok((
        if bytes[0] == b'1' { "CV" } else { "CC" }.to_string(),
        bytes[1] == b'1',
    ))
}

/// Thread-safe single-channel driver for the QJE QJ3005P.
pub struct Qj3005p {
    port: String,
    timeout: Duration,
    ser: Mutex<Option<Box<dyn SerialPort>>>,
}

impl Qj3005p {
    pub fn new(port: impl Into<String>) -> Self {
        Self::with_timeout(port, Duration::from_secs_f64(0.6))
    }

    pub fn with_timeout(port: impl Into<String>, timeout: Duration) -> Self {
        Self {
            port: port.into(),
            timeout,
            ser: Mutex::new(None),
        }
    }

    #[allow(dead_code)]
    pub fn port(&self) -> &str {
        &self.port
    }

    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        self.ser.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<Box<dyn SerialPort>>>, PsuError> {
        self.ser
            .lock()
            .map_err(|_| PsuError::Io("serial lock poisoned".to_string()))
    }

    pub fn open(&self) -> Result<(), PsuError> {
        let mut guard = self.lock()?;
        if guard.is_some() {
            return Ok(());
        }
        let ser = serialport::new(&self.port, BAUDRATE)
            .timeout(self.timeout)
            .data_bits(DataBits::Eight)
            .parity(Parity::None)
            .stop_bits(StopBits::One)
            .flow_control(FlowControl::None)
            .open()
            .map_err(|e| PsuError::Io(e.to_string()))?;
        let _ = ser.clear(ClearBuffer::Input);
        let _ = ser.clear(ClearBuffer::Output);
        *guard = Some(ser);
        Ok(())
    }

    pub fn close(&self) {
        let ser = self.lock().ok().and_then(|mut g| g.take());
        drop(ser);
    }

    fn write_locked(ser: &mut dyn SerialPort, cmd: &str) -> Result<(), PsuError> {
        ser.clear(ClearBuffer::Input)
            .map_err(|e| PsuError::Io(e.to_string()))?;
        ser.clear(ClearBuffer::Output)
            .map_err(|e| PsuError::Io(e.to_string()))?;
        ser.write_all(format!("{cmd}{END}").as_bytes())
            .map_err(|e| PsuError::Io(e.to_string()))?;
        ser.flush().map_err(|e| PsuError::Io(e.to_string()))?;
        Ok(())
    }

    /// Read until newline or timeout. `Ok(None)` means no bytes arrived at all.
    fn read_reply(ser: &mut dyn SerialPort) -> Result<Option<String>, PsuError> {
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            match ser.read(&mut byte) {
                Ok(0) => {
                    if buf.is_empty() {
                        return Ok(None);
                    }
                    break;
                }
                Ok(_) => {
                    if byte[0] == b'\n' {
                        break;
                    }
                    buf.push(byte[0]);
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                    if buf.is_empty() {
                        return Ok(None);
                    }
                    break;
                }
                Err(e) => return Err(PsuError::Io(e.to_string())),
            }
        }
        Ok(Some(String::from_utf8_lossy(&buf).trim().to_string()))
    }

    fn write(&self, cmd: &str) -> Result<(), PsuError> {
        let mut guard = self.lock()?;
        let ser = guard.as_mut().ok_or_else(|| PsuError::Protocol("port not open".to_string()))?;
        Self::write_locked(ser.as_mut(), cmd)
    }

    fn query(&self, cmd: &str) -> Result<String, PsuError> {
        let mut guard = self.lock()?;
        let ser = guard.as_mut().ok_or_else(|| PsuError::Protocol("port not open".to_string()))?;
        Self::write_locked(ser.as_mut(), cmd)?;
        match Self::read_reply(ser.as_mut())? {
            Some(reply) => Ok(reply),
            None => Err(PsuError::Protocol(format!("no reply to '{cmd}'"))),
        }
    }

    // -- queries ---------------------------------------------------------

    pub fn ident(&self) -> Result<String, PsuError> {
        self.query("*IDN?")
    }

    pub fn read_voltage(&self) -> Result<f64, PsuError> {
        let reply = self.query("VOUT1?")?;
        reply
            .parse::<f64>()
            .map_err(|_| PsuError::Protocol(format!("invalid voltage reply '{reply}'")))
    }

    pub fn read_current(&self) -> Result<f64, PsuError> {
        let reply = self.query("IOUT1?")?;
        reply
            .parse::<f64>()
            .map_err(|_| PsuError::Protocol(format!("invalid current reply '{reply}'")))
    }

    /// Return `(mode, output_on)`; mode is "CV" or "CC".
    pub fn status(&self) -> Result<(String, bool), PsuError> {
        let reply = self.query("STATUS?")?;
        parse_status(&reply)
    }

    // -- commands --------------------------------------------------------

    pub fn set_voltage(&self, volts: f64) -> Result<(), PsuError> {
        self.write(&vset_command(volts))
    }

    pub fn set_current(&self, amps: f64) -> Result<(), PsuError> {
        self.write(&iset_command(amps))
    }

    pub fn set(&self, volts: f64, amps: f64) -> Result<(), PsuError> {
        self.set_voltage(volts)?;
        thread::sleep(Duration::from_millis(50));
        self.set_current(amps)
    }

    pub fn output(&self, on: bool) -> Result<(), PsuError> {
        self.write(if on { "OUTPUT1" } else { "OUTPUT0" })?;
        thread::sleep(Duration::from_millis(300)); // let the output settle
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_matches_python_semantics() {
        assert_eq!(clamp(-1.0, MAX_VOLTAGE), 0.0);
        assert_eq!(clamp(12.5, MAX_VOLTAGE), 12.5);
        assert_eq!(clamp(31.0, MAX_VOLTAGE), 30.0);
        assert_eq!(clamp(f64::NAN, MAX_VOLTAGE), 0.0);
    }

    #[test]
    fn command_formatting_matches_protocol() {
        assert_eq!(vset_command(5.0), "VSET1:05.00");
        assert_eq!(vset_command(30.0), "VSET1:30.00");
        assert_eq!(vset_command(-2.0), "VSET1:00.00");
        assert_eq!(vset_command(40.0), "VSET1:30.00");
        assert_eq!(iset_command(1.0), "ISET1:1.000");
        assert_eq!(iset_command(0.1), "ISET1:0.100");
        assert_eq!(iset_command(5.0), "ISET1:5.000");
        assert_eq!(iset_command(7.0), "ISET1:5.000");
        assert_eq!(iset_command(-1.0), "ISET1:0.000");
    }

    #[test]
    fn status_parsing() {
        assert_eq!(parse_status("10").unwrap(), ("CV".to_string(), false));
        assert_eq!(parse_status("11").unwrap(), ("CV".to_string(), true));
        assert_eq!(parse_status("00").unwrap(), ("CC".to_string(), false));
        assert_eq!(parse_status("01").unwrap(), ("CC".to_string(), true));
        assert!(matches!(parse_status("2"), Err(PsuError::Protocol(_))));
        assert!(matches!(parse_status(""), Err(PsuError::Protocol(_))));
    }

    #[test]
    fn unopened_port_is_reported_as_protocol_error() {
        let psu = Qj3005p::new("COM_DOES_NOT_EXIST");
        assert!(!psu.is_open());
        assert!(psu.read_voltage().is_err());
    }
}
