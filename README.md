# QJE QJ3005P Control

Windows desktop app for the QJE QJ3005P (30 V / 5 A programmable DC bench power supply) over USB serial.

- `psu.py` — serial driver (`pyserial`, 9600 8N1, ASCII protocol with literal `\n` terminator).
- `app.py` — Tkinter GUI: live voltage / current / power, CV/CC mode, output state, setpoint entry, output toggle.

## Requirements

- Python 3.9+ with Tkinter
- `pyserial>=3.5` (`pip install -r requirements.txt`)
- QJE QJ3005P connected via USB (CP210x driver; auto-detects `COM9` or the first port)

## Usage

```bash
python app.py                 # launch GUI (auto-picks COM9)
python app.py --port COM3     # explicit port
python app.py --selftest      # read-only connectivity check
```

## Protocol notes

Commands: `*IDN?`, `VOUT1?`, `IOUT1?`, `STATUS?`, `VSET1:xx.xx`, `ISET1:x.xxx`, `OUTPUT0`, `OUTPUT1`.
Terminator is the two characters `\` + `n` (not CR/LF). While the serial port is open, the front-panel keys are locked by the firmware; close the port (or power-cycle) to regain them.

Protocol cross-checked against [techrabbit58/QL3005P](https://github.com/techrabbit58/QL3005P) (MIT) and [Misery7100/QJE-Power-Supply-Control](https://github.com/Misery7100/QJE-Power-Supply-Control) (MIT).
