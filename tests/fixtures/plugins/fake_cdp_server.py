#!/usr/bin/env python3
import base64
import hashlib
import json
import os
import socket
import sys

port_file = sys.argv[1]
server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("127.0.0.1", 0))
server.listen(16)
port = server.getsockname()[1]
tmp = port_file + ".tmp"
with open(tmp, "w") as handle:
    handle.write(str(port) + "\n")
os.replace(tmp, port_file)


def recv_headers(conn):
    data = b""
    while b"\r\n\r\n" not in data:
        chunk = conn.recv(4096)
        if not chunk:
            break
        data += chunk
    return data


def send_ws_text(conn, text):
    payload = text.encode("utf-8")
    header = bytes([0x81])
    if len(payload) < 126:
        header += bytes([len(payload)])
    elif len(payload) < 65536:
        header += bytes([126]) + len(payload).to_bytes(2, "big")
    else:
        header += bytes([127]) + len(payload).to_bytes(8, "big")
    conn.sendall(header + payload)


def handle_ws(conn, headers):
    key = None
    for line in headers.decode("utf-8", "replace").split("\r\n"):
        if line.lower().startswith("sec-websocket-key:"):
            key = line.split(":", 1)[1].strip()
    if key is None:
        conn.close()
        return
    accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
    conn.sendall(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: " + accept + "\r\n\r\n").encode())
    buf = b""
    while True:
        while len(buf) < 2:
            chunk = conn.recv(4096)
            if not chunk:
                conn.close()
                return
            buf += chunk
        b0 = buf[0]
        b1 = buf[1]
        opcode = b0 & 0x0F
        masked = (b1 & 0x80) != 0
        length = b1 & 0x7F
        idx = 2
        if length == 126:
            while len(buf) < 4:
                buf += conn.recv(4096)
            length = int.from_bytes(buf[2:4], "big")
            idx = 4
        elif length == 127:
            while len(buf) < 10:
                buf += conn.recv(4096)
            length = int.from_bytes(buf[2:10], "big")
            idx = 10
        mask = b""
        if masked:
            while len(buf) < idx + 4:
                buf += conn.recv(4096)
            mask = buf[idx:idx + 4]
            idx += 4
        while len(buf) < idx + length:
            chunk = conn.recv(4096)
            if not chunk:
                conn.close()
                return
            buf += chunk
        payload = bytearray(buf[idx:idx + length])
        buf = buf[idx + length:]
        if masked:
            for i in range(length):
                payload[i] ^= mask[i % 4]
        if opcode == 8:
            conn.close()
            return
        if opcode == 9:
            continue
        if opcode == 1:
            message = json.loads(bytes(payload).decode("utf-8"))
            reply = {"id": message.get("id"), "result": {"result": {"type": "undefined"}}}
            send_ws_text(conn, json.dumps(reply))
            conn.close()
            return


while True:
    conn, _ = server.accept()
    try:
        raw = recv_headers(conn)
        if not raw:
            conn.close()
            continue
        head = raw.split(b"\r\n\r\n", 1)[0]
        first = head.split(b"\r\n", 1)[0].decode("utf-8", "replace")
        parts = first.split()
        if len(parts) < 2:
            conn.close()
            continue
        path = parts[1]
        if path.startswith("/json"):
            tab = {
                "id": "ctx-1",
                "title": "SharedJSContext",
                "url": "https://steamloopback.host/index.html",
                "webSocketDebuggerUrl": "ws://127.0.0.1:%d/devtools/page/ctx-1" % port,
            }
            body = json.dumps([tab]).encode()
            resp = (
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %d\r\nConnection: close\r\n\r\n"
                % len(body)
            ).encode() + body
            conn.sendall(resp)
            conn.close()
            continue
        if path.startswith("/devtools/"):
            handle_ws(conn, head)
            continue
        conn.sendall(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        conn.close()
    except Exception:
        try:
            conn.close()
        except Exception:
            pass
