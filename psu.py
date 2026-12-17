"""QJE QJ3005P serial driver.

Protocol per techrabbit58/QL3005P and Misery7100/QJE-Power-Supply-Control:
9600 8N1, ASCII commands, terminator is a literal backslash-n (NOT CR/LF).
Tested against QJE3005PV1.0 hardware.
"""
from __future__ import annotations

import threading
import time

import serial

MAX_VOLTAGE = 30.0
MAX_CURRENT = 5.0
BAUDRATE = 9600
_END = "\\n"  # device quirk: literal '\' + 'n'


class PSUError(RuntimeError):
    """Serial protocol or device error."""


def _clamp(value: float, limit: float) -> float:
    return min(limit, max(0.0, value))


class QJ3005P:
    """Thread-safe single-channel driver for the QJE QJ3005P."""

    def __init__(self, port: str = "COM9", timeout: float = 0.6) -> None:
        self.port = port
        self.timeout = timeout
        self._ser: serial.Serial | None = None
        self._lock = threading.Lock()

    @property
    def is_open(self) -> bool:
        ser = self._ser
        return ser is not None and ser.is_open

    def open(self) -> None:
        with self._lock:
            if self._ser is not None and self._ser.is_open:
                return
            ser = serial.Serial(
                self.port,
                BAUDRATE,
                timeout=self.timeout,
                write_timeout=1.0,
            )
            ser.reset_input_buffer()
            ser.reset_output_buffer()
            self._ser = ser

    def close(self) -> None:
        with self._lock:
            ser, self._ser = self._ser, None
        if ser is not None:
            try:
                ser.close()
            except Exception:
                pass

    def _write(self, cmd: str) -> None:
        with self._lock:
            ser = self._ser
            if ser is None or not ser.is_open:
                raise PSUError("port not open")
            ser.reset_input_buffer()
            ser.reset_output_buffer()
            ser.write((cmd + _END).encode("ascii"))
            ser.flush()

    def _query(self, cmd: str) -> str:
        with self._lock:
            ser = self._ser
            if ser is None or not ser.is_open:
                raise PSUError("port not open")
            ser.reset_input_buffer()
            ser.reset_output_buffer()
            ser.write((cmd + _END).encode("ascii"))
            ser.flush()
            raw = ser.readline()
            if not raw:
                raise PSUError(f"no reply to {cmd!r}")
            return raw.decode("ascii", errors="replace").strip()

    # -- queries ---------------------------------------------------------

    def ident(self) -> str:
        return self._query("*IDN?")

    def read_voltage(self) -> float:
        return float(self._query("VOUT1?"))

    def read_current(self) -> float:
        return float(self._query("IOUT1?"))

    def status(self) -> tuple[str, bool]:
        """Return (mode, output_on); mode is 'CV' or 'CC'."""
        reply = self._query("STATUS?")
        if len(reply) < 2 or reply[0] not in "01" or reply[1] not in "01":
            raise PSUError(f"unexpected STATUS? reply {reply!r}")
        return ("CV" if reply[0] == "1" else "CC"), reply[1] == "1"

    # -- commands --------------------------------------------------------

    def set_voltage(self, volts: float) -> None:
        self._write(f"VSET1:{_clamp(volts, MAX_VOLTAGE):05.2f}")

    def set_current(self, amps: float) -> None:
        self._write(f"ISET1:{_clamp(amps, MAX_CURRENT):05.3f}")

    def set(self, volts: float, amps: float) -> None:
        self.set_voltage(volts)
        time.sleep(0.05)
        self.set_current(amps)

    def output(self, on: bool) -> None:
        self._write("OUTPUT1" if on else "OUTPUT0")
        time.sleep(0.3)  # let the output settle
