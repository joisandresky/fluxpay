#!/usr/bin/env python3
"""Sample FluxPay merchant webhook consumer.

Verifies the FluxPay-Signature header (HMAC-SHA256 over ``timestamp + '.' + raw_body``),
enforces the timestamp tolerance, and durably deduplicates event IDs in SQLite before
returning 2xx. Use fake data only; this example is for the local sandbox.
"""

import hashlib
import hmac
import json
import os
import sqlite3
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SECRET = os.environ.get("FLUXPAY_WEBHOOK_SECRET", "").encode()
PORT = int(os.environ.get("PORT", "9090"))
HOST = os.environ.get("HOST", "127.0.0.1")
DB_PATH = os.environ.get("WEBHOOK_DB", "webhook_events.sqlite3")
TOLERANCE_SECONDS = 300

if not SECRET:
    raise SystemExit("FLUXPAY_WEBHOOK_SECRET is required")


def init_db() -> None:
    with sqlite3.connect(DB_PATH) as connection:
        connection.execute(
            "CREATE TABLE IF NOT EXISTS received_events ("
            "event_id TEXT PRIMARY KEY, event_type TEXT, payload TEXT, received_at INTEGER)"
        )


def durable_accept(event_id: str, event_type: str, payload: str) -> bool:
    with sqlite3.connect(DB_PATH) as connection:
        try:
            connection.execute(
                "INSERT INTO received_events (event_id, event_type, payload, received_at) "
                "VALUES (?, ?, ?, ?)",
                (event_id, event_type, payload, int(time.time())),
            )
            return True
        except sqlite3.IntegrityError:
            return False


class Handler(BaseHTTPRequestHandler):
    def do_POST(self) -> None:  # noqa: N802
        if self.path != "/webhook":
            self.send_response(404)
            self.end_headers()
            return
        length = int(self.headers.get("Content-Length", "0"))
        if length <= 0 or length > 256 * 1024:
            self.send_response(400)
            self.end_headers()
            return
        raw_body = self.rfile.read(length)
        timestamp_value = self.headers.get("FluxPay-Timestamp", "")
        signature_header = self.headers.get("FluxPay-Signature", "")
        event_id = self.headers.get("FluxPay-Event-Id", "")
        try:
            timestamp = int(timestamp_value)
        except ValueError:
            self.send_response(401)
            self.end_headers()
            return
        if abs(int(time.time()) - timestamp) > TOLERANCE_SECONDS:
            self.send_response(401)
            self.end_headers()
            return
        expected = hmac.new(
            SECRET,
            timestamp_value.encode() + b"." + raw_body,
            hashlib.sha256,
        ).hexdigest()
        provided = signature_header.removeprefix("v1=")
        if not hmac.compare_digest(expected, provided):
            self.send_response(401)
            self.end_headers()
            return
        try:
            event = json.loads(raw_body)
        except json.JSONDecodeError:
            self.send_response(400)
            self.end_headers()
            return
        if event.get("id") != event_id:
            self.send_response(400)
            self.end_headers()
            return
        inserted = durable_accept(event_id, event.get("type", ""), raw_body.decode())
        response = {"received": True, "duplicate": not inserted}
        body = json.dumps(response).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
        self.log_message("accepted %s duplicate=%s", event_id, not inserted)


if __name__ == "__main__":
    init_db()
    server = ThreadingHTTPServer((HOST, PORT), Handler)
    print(f"FluxPay sample webhook consumer listening on http://{HOST}:{PORT}/webhook")
    server.serve_forever()
