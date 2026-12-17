#!/usr/bin/env python3
"""QJE QJ3005P bench power supply control app (Tkinter + pyserial, Windows)."""
from __future__ import annotations

import argparse
import queue
import sys
import threading
import tkinter as tk

import serial
import serial.tools.list_ports as list_ports

from psu import MAX_CURRENT, MAX_VOLTAGE, PSUError, QJ3005P

BG = "#0f1419"
CARD = "#182028"
FG = "#e6edf3"
MUTED = "#8b98a5"
ACCENT = "#2fd07f"
WARN = "#f0a020"
ERR = "#f05050"
DIM = "#3a4753"


class Worker(threading.Thread):
    """Owns the serial port; polls readings and executes UI commands."""

    POLL = 0.35

    def __init__(self, port: str) -> None:
        super().__init__(daemon=True)
        self.port = port
        self._cmds: queue.Queue = queue.Queue()
        self._stop = threading.Event()
        self._lock = threading.Lock()
        self._state = {
            "connected": False,
            "ident": "",
            "voltage": None,
            "current": None,
            "mode": "",
            "output": None,
            "message": f"Connecting to {port}...",
            "error": False,
        }

    def stop(self) -> None:
        self._stop.set()

    def submit(self, name: str, *args) -> None:
        self._cmds.put((name, args))

    def snapshot(self) -> dict:
        with self._lock:
            return dict(self._state)

    def _update(self, **kw) -> None:
        with self._lock:
            self._state.update(kw)

    def _poll(self, psu: QJ3005P) -> None:
        v = psu.read_voltage()
        i = psu.read_current()
        mode, out = psu.status()
        self._update(voltage=v, current=i, mode=mode, output=out, error=False)

    def _run_cmd(self, psu: QJ3005P, name: str, args: tuple) -> None:
        try:
            if name == "apply":
                v, a = args
                psu.set(v, a)
                self._update(message=f"Setpoints applied: {v:.2f} V / {a:.3f} A")
            elif name == "output":
                (on,) = args
                psu.output(on)
                self._update(message=f"Output {'enabled' if on else 'disabled'}")
            self._poll(psu)
        except Exception as exc:
            self._update(message=str(exc), error=True)

    def run(self) -> None:
        psu = QJ3005P(self.port)
        try:
            psu.open()
            ident = psu.ident()
            self._update(
                connected=True,
                ident=ident,
                message=f"Connected {self.port} — {ident}",
                error=False,
            )
            while not self._stop.is_set():
                try:
                    name, args = self._cmds.get_nowait()
                except queue.Empty:
                    pass
                else:
                    self._run_cmd(psu, name, args)
                    continue
                try:
                    self._poll(psu)
                except PSUError as exc:
                    self._update(message=str(exc), error=True)
                except serial.SerialException as exc:
                    self._update(connected=False, message=str(exc), error=True)
                    break
                self._stop.wait(self.POLL)
        except (serial.SerialException, PSUError, OSError) as exc:
            self._update(connected=False, message=str(exc), error=True)
        finally:
            psu.close()
            self._update(connected=False)


class App(tk.Tk):
    def __init__(self, port: str | None = None) -> None:
        super().__init__()
        self.title("QJE QJ3005P Control")
        self.configure(bg=BG)
        self.geometry("540x470")
        self.minsize(500, 450)
        self.worker: Worker | None = None
        self._port_menu_var = tk.StringVar()
        self._ports: list[str] = []
        self._build()
        self.protocol("WM_DELETE_WINDOW", self._on_close)
        self._refresh_ports(select=port)
        if port is None and self._ports:
            pass
        self._connect()
        self.after(120, self._tick)

    # -- layout ----------------------------------------------------------

    def _build(self) -> None:
        header = tk.Frame(self, bg=BG)
        header.pack(fill="x", padx=16, pady=(14, 8))
        tk.Label(
            header, text="QJE QJ3005P", bg=BG, fg=FG,
            font=("Segoe UI Semibold", 16),
        ).pack(side="left")
        self.id_label = tk.Label(
            header, text="", bg=BG, fg=MUTED, font=("Consolas", 10),
        )
        self.id_label.pack(side="left", padx=(10, 0))

        self.connect_btn = tk.Button(
            header, text="Disconnect", command=self._toggle_conn,
            bg=CARD, fg=FG, activebackground=DIM, activeforeground=FG,
            relief="flat", padx=12, pady=4, cursor="hand2",
            font=("Segoe UI", 10),
        )
        self.connect_btn.pack(side="right")
        self.port_menu = tk.OptionMenu(header, self._port_menu_var, "")
        self.port_menu.configure(
            bg=CARD, fg=FG, activebackground=DIM, activeforeground=FG,
            relief="flat", highlightthickness=0, width=7,
        )
        self.port_menu["menu"].configure(bg=CARD, fg=FG)
        self.port_menu.pack(side="right", padx=(0, 8))
        tk.Button(
            header, text="⟳", command=lambda: self._refresh_ports(),
            bg=CARD, fg=FG, activebackground=DIM, activeforeground=FG,
            relief="flat", padx=8, pady=3, cursor="hand2",
        ).pack(side="right", padx=(0, 6))

        # Readings cards
        cards = tk.Frame(self, bg=BG)
        cards.pack(fill="x", padx=16, pady=8)
        self.volt_label = self._card(cards, "VOLTAGE", "V")
        self.curr_label = self._card(cards, "CURRENT", "A")
        self.pow_label = self._card(cards, "POWER", "W")

        # Mode / output badges
        badges = tk.Frame(self, bg=BG)
        badges.pack(fill="x", padx=16, pady=(2, 8))
        self.mode_badge = tk.Label(
            badges, text="MODE —", bg=CARD, fg=MUTED,
            font=("Segoe UI Semibold", 10), padx=12, pady=4,
        )
        self.mode_badge.pack(side="left")
        self.out_badge = tk.Label(
            badges, text="OUTPUT —", bg=CARD, fg=MUTED,
            font=("Segoe UI Semibold", 10), padx=12, pady=4,
        )
        self.out_badge.pack(side="left", padx=(8, 0))

        # Setpoints
        ctl = tk.Frame(self, bg=BG)
        ctl.pack(fill="x", padx=16, pady=6)
        tk.Label(ctl, text="Voltage (V)", bg=BG, fg=MUTED,
                 font=("Segoe UI", 9)).grid(row=0, column=0, sticky="w")
        tk.Label(ctl, text="Current (A)", bg=BG, fg=MUTED,
                 font=("Segoe UI", 9)).grid(row=0, column=1, sticky="w", padx=(10, 0))
        self.volt_entry = self._entry(ctl, "5.00")
        self.volt_entry.grid(row=1, column=0, sticky="ew", pady=(2, 0))
        self.curr_entry = self._entry(ctl, "1.000")
        self.curr_entry.grid(row=1, column=1, sticky="ew", padx=(10, 0), pady=(2, 0))
        self.apply_btn = tk.Button(
            ctl, text="Apply setpoints", command=self._apply,
            bg="#22303c", fg=FG, activebackground=DIM, activeforeground=FG,
            relief="flat", padx=12, pady=6, cursor="hand2",
            font=("Segoe UI", 10),
        )
        self.apply_btn.grid(row=1, column=2, sticky="ew", padx=(10, 0), pady=(2, 0))
        ctl.columnconfigure(0, weight=1)
        ctl.columnconfigure(1, weight=1)

        self.output_btn = tk.Button(
            self, text="OUTPUT: —", command=self._toggle_output,
            bg=CARD, fg=MUTED, activebackground=DIM, activeforeground=FG,
            relief="flat", pady=10, cursor="hand2",
            font=("Segoe UI Semibold", 12),
        )
        self.output_btn.pack(fill="x", padx=16, pady=(8, 4))

        # Status bar
        self.status = tk.Label(
            self, text="", bg=BG, fg=MUTED, anchor="w",
            font=("Segoe UI", 9),
        )
        self.status.pack(fill="x", padx=16, pady=(4, 10))

    def _card(self, parent: tk.Frame, title: str, unit: str) -> tk.Label:
        card = tk.Frame(parent, bg=CARD)
        card.pack(side="left", fill="both", expand=True, padx=(0, 8) if title != "POWER" else 0)
        tk.Label(card, text=title, bg=CARD, fg=MUTED,
                 font=("Segoe UI", 9)).pack(anchor="w", padx=12, pady=(8, 0))
        row = tk.Frame(card, bg=CARD)
        row.pack(anchor="w", padx=12, pady=(0, 10))
        val = tk.Label(row, text="--.--", bg=CARD, fg=FG,
                       font=("Consolas", 26, "bold"))
        val.pack(side="left")
        tk.Label(row, text=unit, bg=CARD, fg=MUTED,
                 font=("Segoe UI", 11)).pack(side="left", anchor="s", padx=(4, 0), pady=(0, 6))
        return val

    def _entry(self, parent: tk.Frame, default: str) -> tk.Entry:
        e = tk.Entry(
            parent, bg=CARD, fg=FG, insertbackground=FG, relief="flat",
            font=("Consolas", 12), width=8,
        )
        e.insert(0, default)
        return e

    # -- connection ------------------------------------------------------

    def _refresh_ports(self, select: str | None = None) -> None:
        ports = [p.device for p in list_ports.comports()]
        self._ports = ports
        menu = self.port_menu["menu"]
        menu.delete(0, "end")
        for p in ports:
            menu.add_command(label=p, command=lambda v=p: self._port_menu_var.set(v))
        current = self._port_menu_var.get()
        if select and select in ports:
            self._port_menu_var.set(select)
        elif current not in ports:
            self._port_menu_var.set("COM9" if "COM9" in ports else (ports[0] if ports else ""))

    def _toggle_conn(self) -> None:
        if self.worker is not None:
            self._disconnect()
        else:
            self._connect()

    def _connect(self) -> None:
        port = self._port_menu_var.get().strip()
        if not port:
            self.status.configure(text="No serial port selected", fg=ERR)
            return
        self.worker = Worker(port)
        self.worker.start()
        self.connect_btn.configure(text="Disconnect")

    def _disconnect(self) -> None:
        w, self.worker = self.worker, None
        if w is not None:
            w.stop()
            w.join(timeout=1.5)
        self.volt_label.configure(text="--.--")
        self.curr_label.configure(text="--.--")
        self.pow_label.configure(text="--.--")
        self.id_label.configure(text="")
        self.mode_badge.configure(text="MODE —", fg=MUTED)
        self.out_badge.configure(text="OUTPUT —", fg=MUTED)
        self.output_btn.configure(text="OUTPUT: —", bg=CARD, fg=MUTED)
        self.status.configure(text="Disconnected", fg=MUTED)

    # -- actions ---------------------------------------------------------

    def _apply(self) -> None:
        if self.worker is None:
            self.status.configure(text="Not connected", fg=ERR)
            return
        try:
            v = float(self.volt_entry.get().replace(",", "."))
            a = float(self.curr_entry.get().replace(",", "."))
        except ValueError:
            self.status.configure(text="Invalid number in voltage/current", fg=ERR)
            return
        if not (0.0 <= v <= MAX_VOLTAGE):
            self.status.configure(text=f"Voltage must be 0–{MAX_VOLTAGE:g} V", fg=ERR)
            return
        if not (0.0 <= a <= MAX_CURRENT):
            self.status.configure(text=f"Current must be 0–{MAX_CURRENT:g} A", fg=ERR)
            return
        self.worker.submit("apply", v, a)

    def _toggle_output(self) -> None:
        if self.worker is None:
            return
        st = self.worker.snapshot()
        if st["output"] is None:
            return
        self.worker.submit("output", not st["output"])

    # -- UI refresh ------------------------------------------------------

    def _tick(self) -> None:
        w = self.worker
        if w is not None:
            st = w.snapshot()
            if st["connected"]:
                v, i = st["voltage"], st["current"]
                if v is not None:
                    self.volt_label.configure(text=f"{v:5.2f}")
                if i is not None:
                    self.curr_label.configure(text=f"{i:5.3f}")
                if v is not None and i is not None:
                    self.pow_label.configure(text=f"{v * i:5.2f}")
                self.id_label.configure(text=st["ident"])
                mode = st["mode"]
                if mode:
                    self.mode_badge.configure(
                        text=f"MODE {mode}",
                        fg=ACCENT if mode == "CV" else WARN,
                    )
                if st["output"] is not None:
                    on = st["output"]
                    self.out_badge.configure(
                        text="OUTPUT ON" if on else "OUTPUT OFF",
                        fg=ACCENT if on else MUTED,
                    )
                    self.output_btn.configure(
                        text="Click to disable output" if on else "Click to enable output",
                        bg="#3a1f1f" if on else "#143526",
                        fg=FG if on else ACCENT,
                    )
            else:
                for lbl in (self.volt_label, self.curr_label, self.pow_label):
                    lbl.configure(text="--.--")
                self.mode_badge.configure(text="MODE —", fg=MUTED)
                self.out_badge.configure(text="OUTPUT —", fg=MUTED)
                self.output_btn.configure(text="OUTPUT: —", bg=CARD, fg=MUTED)
                self.id_label.configure(text="")
            self.status.configure(
                text=st["message"], fg=ERR if st["error"] else MUTED,
            )
            self.connect_btn.configure(text="Disconnect")
        self.after(120, self._tick)

    def _on_close(self) -> None:
        print("window close requested", flush=True)
        w, self.worker = self.worker, None
        if w is not None:
            w.stop()
            w.join(timeout=1.5)
        self.destroy()


def selftest(port: str) -> int:
    """Read-only connectivity check (does not change any setpoint/output)."""
    psu = QJ3005P(port)
    try:
        psu.open()
        ident = psu.ident()
        v = psu.read_voltage()
        i = psu.read_current()
        mode, on = psu.status()
        print(f"port={port} idn={ident} voltage={v:.2f}V current={i:.3f}A "
              f"power={v * i:.2f}W mode={mode} output={'ON' if on else 'OFF'}")
        return 0
    except Exception as exc:
        print(f"FAIL {type(exc).__name__}: {exc}")
        return 1
    finally:
        psu.close()


def main() -> int:
    ap = argparse.ArgumentParser(description="QJE QJ3005P control app")
    ap.add_argument("--port", help="serial port (default COM9 or first found)")
    ap.add_argument("--selftest", action="store_true", help="read-only check, no GUI")
    args = ap.parse_args()

    if args.selftest:
        port = args.port or ("COM9" if any(p.device == "COM9" for p in list_ports.comports())
                             else (list_ports.comports()[0].device if list_ports.comports() else "COM9"))
        return selftest(port)

    port = args.port
    if port is None:
        devices = [p.device for p in list_ports.comports()]
        port = "COM9" if "COM9" in devices else (devices[0] if devices else "COM9")
    print(f"starting GUI on {port}", flush=True)
    App(port).mainloop()
    print("mainloop returned", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
