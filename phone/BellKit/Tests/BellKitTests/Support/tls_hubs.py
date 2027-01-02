"""Small HTTPS servers for PinnedTransportTests: one like a hub, and impostors.

    python3 -I -B tls_hubs.py FOLDER

Makes its certificates in FOLDER with openssl, shaped like those of the host
program (crates/yebisu-bell/src/tls/authority.rs), prints one JSON line with the
pinned fingerprint and the port of every server, and ends when its input closes.
"""
import hashlib
import http.server
import json
from pathlib import Path
import ssl
import subprocess
import sys
import threading

CONFIG = """
[req]
distinguished_name = name
prompt = no
[name]
CN = {name}
[ca]
basicConstraints = critical, CA:TRUE, pathlen:0
keyUsage = critical, keyCertSign, cRLSign
extendedKeyUsage = serverAuth
subjectKeyIdentifier = hash
nameConstraints = critical, permitted;IP:127.0.0.0/255.0.0.0, permitted;IP:100.64.0.0/255.192.0.0, permitted;DNS:localhost
[leaf]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = {names}
"""


def openssl(*arguments):
    # The system's own on a Mac, whatever else is installed.
    program = "/usr/bin/openssl" if Path("/usr/bin/openssl").exists() else "openssl"
    subprocess.run([program, *map(str, arguments)], check=True, capture_output=True)


def request(folder, name, names="IP:127.0.0.1"):
    """A key and a request for it; returns the path without its ending."""
    path = folder / name
    path.with_suffix(".cnf").write_text(CONFIG.format(name=name, names=names))
    openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", path.with_suffix(".key"))
    openssl("req", "-new", "-sha256", "-key", path.with_suffix(".key"), "-config", path.with_suffix(".cnf"),
            "-out", path.with_suffix(".csr"))
    return path


def authority(folder, name):
    path = request(folder, name)
    openssl("x509", "-req", "-sha256", "-days", "300", "-in", path.with_suffix(".csr"), "-signkey",
            path.with_suffix(".key"), "-extfile", path.with_suffix(".cnf"), "-extensions", "ca", "-set_serial", "1",
            "-out", path.with_suffix(".pem"))
    return path


def chain(folder, name, issuer, names, *, whole=True):
    """A server's certificate, and behind it that of its authority."""
    path = request(folder, name, names)
    openssl("x509", "-req", "-sha256", "-days", "90", "-in", path.with_suffix(".csr"), "-CA", issuer.with_suffix(".pem"),
            "-CAkey", issuer.with_suffix(".key"), "-set_serial", "2", "-extfile", path.with_suffix(".cnf"),
            "-extensions", "leaf", "-out", path.with_suffix(".pem"))
    if whole:
        path.with_suffix(".pem").write_text(path.with_suffix(".pem").read_text() + issuer.with_suffix(".pem").read_text())
    return path


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    asked = []

    def do_GET(self):
        Handler.asked.append(self.path)
        moved = self.path == "/moved"
        body = json.dumps(Handler.asked).encode()
        self.send_response(302 if moved else 200)
        if moved:
            self.send_header("Location", "/elsewhere")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, *_):
        """A client that refuses the certificate is what some tests are about."""


def serve(path):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(path.with_suffix(".pem"), path.with_suffix(".key"))
    server = Server(("127.0.0.1", 0), Handler)
    # The handshake belongs to the connection's own thread.
    server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server.server_address[1]


def main():
    folder = Path(sys.argv[1])
    hub, stranger = authority(folder, "hub"), authority(folder, "stranger")
    ports = {
        "hub": serve(chain(folder, "server", hub, "IP:127.0.0.1, DNS:localhost")),
        # The same names, signed by somebody else.
        "stranger": serve(chain(folder, "impostor", stranger, "IP:127.0.0.1")),
        # A certificate of the hub's authority for another address.
        "elsewhere": serve(chain(folder, "other", hub, "IP:127.0.0.9")),
        # Without the authority nothing shows that it is the pinned one.
        "alone": serve(chain(folder, "alone", hub, "IP:127.0.0.1", whole=False)),
    }
    pinned = hashlib.sha256(ssl.PEM_cert_to_DER_cert(hub.with_suffix(".pem").read_text())).hexdigest()
    print(json.dumps({"fingerprint": pinned, "ports": ports}), flush=True)
    sys.stdin.read()


if __name__ == "__main__":
    main()
