#!/usr/bin/env python3
import http.server
import os
import socketserver
import sys

port_file = sys.argv[1]
directory = sys.argv[2]


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=directory, **kwargs)

    def log_message(self, *args):
        pass


with socketserver.TCPServer(("127.0.0.1", 0), Handler) as httpd:
    port = httpd.server_address[1]
    tmp = port_file + ".tmp"
    with open(tmp, "w") as handle:
        handle.write(str(port) + "\n")
    os.replace(tmp, port_file)
    httpd.serve_forever()
