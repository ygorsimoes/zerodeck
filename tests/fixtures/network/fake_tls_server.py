#!/usr/bin/env python3
"""Loopback TLS test server for native tests.

Usage: fake_tls_server.py CERT KEY PORT_FILE COUNT [MODE]

Modes preserve the HTTP response shape each suite asserts:
- `github`: release client JSON body with the observed SNI.
- `controller`: controller fetch body `ctl-https-ok sni=<sni>`.
- `daemon`: daemon fetch body `https-ok sni=<sni>` with `X-Received-Sni` and HEAD support.
- `tls` (default): `tls_native` body `ok sni=<sni>` with `X-Received-Sni` and HEAD support.
"""

import os
import socket
import ssl
import sys

cert, key, port_file, count = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
mode = sys.argv[5] if len(sys.argv) > 5 else "tls"

ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.minimum_version = ssl.TLSVersion.TLSv1_2
ctx.set_alpn_protocols(["http/1.1"])
ctx.load_cert_chain(certfile=cert, keyfile=key)
sni_seen = {"v": ""}


def on_sni(_sock, name, _ctx):
    sni_seen["v"] = name or ""


ctx.sni_callback = on_sni

srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 0))
srv.listen(8)
srv.settimeout(10.0)
port = srv.getsockname()[1]
tmp = port_file + ".tmp"
with open(tmp, "w") as handle:
    handle.write(str(port))
os.replace(tmp, port_file)

for _ in range(count):
    try:
        conn, _ = srv.accept()
    except OSError:
        break
    sni_seen["v"] = ""
    conn.settimeout(5.0)
    try:
        with ctx.wrap_socket(conn, server_side=True) as tls_sock:
            data = b""
            while b"\r\n\r\n" not in data and len(data) < 16384:
                chunk = tls_sock.recv(4096)
                if not chunk:
                    break
                data += chunk
            line = data.split(b"\r\n", 1)[0].decode("latin1", "replace")
            method = line.split(" ", 1)[0] if line else "GET"
            sni = sni_seen["v"]
            if mode == "github":
                body = ('{"id":42,"tag_name":"v1.2.3","draft":true,"sni":"' + sni + '"}').encode("utf-8")
                hdr = (
                    "HTTP/1.1 200 OK\r\n"
                    "Content-Type: application/json\r\n"
                    f"Content-Length: {len(body)}\r\n"
                    "Connection: close\r\n\r\n"
                ).encode("latin1")
                tls_sock.sendall(hdr + body)
            else:
                if mode == "controller":
                    body = f"ctl-https-ok sni={sni}".encode("utf-8")
                    hdr = (
                        "HTTP/1.1 200 OK\r\n"
                        f"Content-Length: {len(body)}\r\n"
                        "Connection: close\r\n\r\n"
                    ).encode("latin1")
                else:
                    prefix = "https-ok" if mode == "daemon" else "ok"
                    body = f"{prefix} sni={sni}".encode("utf-8")
                    hdr = (
                        "HTTP/1.1 200 OK\r\n"
                        f"Content-Length: {len(body)}\r\n"
                        f"X-Received-Sni: {sni}\r\n"
                        "Content-Type: text/plain\r\n"
                        "Connection: close\r\n\r\n"
                    ).encode("latin1")
                tls_sock.sendall(hdr if method == "HEAD" else hdr + body)
            try:
                tls_sock.unwrap()
            except OSError:
                pass
    except (ssl.SSLError, OSError):
        try:
            conn.close()
        except OSError:
            pass

srv.close()
