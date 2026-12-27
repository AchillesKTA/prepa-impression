# -*- coding: utf-8 -*-
"""Install the packed Prépa impression zip into the running SolidCraft."""
import json
import os
import socket
from pathlib import Path

from manifeste import VERSION, zip_path

control = Path(os.environ["LOCALAPPDATA"]) / "SolidCraft" / "control"
port = int((control / "current.port").read_text(encoding="utf-8").strip())
token = (control / f"{port}.token").read_text(encoding="utf-8").strip()


def execute(command, params, wait=60):
    msg = {"token": token, "id": 1, "method": "engine.execute", "params": {"command": command, "params": params}}
    sock = socket.create_connection(("127.0.0.1", port), timeout=wait)
    try:
        sock.settimeout(wait)
        sock.sendall((json.dumps(msg) + "\n").encode("utf-8"))
        buf = b""
        while b"\n" not in buf:
            chunk = sock.recv(1 << 20)
            if not chunk:
                break
            buf += chunk
    finally:
        sock.close()
    reply = json.loads(buf.split(b"\n", 1)[0].decode("utf-8"))
    if not reply.get("ok"):
        raise RuntimeError(json.dumps(reply.get("error"), ensure_ascii=False))
    return reply["result"]


dry = execute("plugin.install", {"path": str(zip_path), "dry_run": True})
result = execute(
    "plugin.install",
    {
        "path": str(zip_path),
        "replace": True,
        "approval": dry["approval"],
        "archive": dry["archive"],
        "approve": {"folders": []},
    },
)
print(result.get("installed"), result.get("name"), result.get("version"), "attendu", VERSION)
