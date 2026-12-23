import base64
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import urllib.request


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_version(port: int, timeout: float = 5.0) -> dict:
    deadline = time.monotonic() + timeout
    url = f"http://127.0.0.1:{port}/json/version"
    last_err = None
    while time.monotonic() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=1) as r:
                return json.loads(r.read().decode("utf-8"))
        except Exception as err:
            last_err = err
            time.sleep(0.05)
    raise RuntimeError(f"servidor CDP nao respondeu em {url}: {last_err}")


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError(f"conexao encerrada ao ler {n} bytes (recebidos {len(buf)})")
        buf.extend(chunk)
    return bytes(buf)


def ws_connect(host: str, port: int, path: str) -> socket.socket:
    sock = socket.create_connection((host, port), timeout=5)
    key = base64.b64encode(os.urandom(16)).decode("ascii")
    req = (
        f"GET {path} HTTP/1.1\r\n"
        f"Host: {host}:{port}\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Key: {key}\r\n"
        "Sec-WebSocket-Version: 13\r\n\r\n"
    )
    sock.sendall(req.encode("ascii"))
    buf = b""
    while b"\r\n\r\n" not in buf:
        chunk = sock.recv(4096)
        if not chunk:
            raise EOFError("handshake WebSocket interrompido")
        buf += chunk
    return sock


def ws_send_json(sock: socket.socket, payload: dict) -> dict:
    raw = json.dumps(payload).encode("utf-8")
    mask = os.urandom(4)
    header = bytearray([0x81])
    n = len(raw)
    if n < 126:
        header.append(0x80 | n)
    elif n <= 65535:
        header.append(0x80 | 126)
        header.extend(struct.pack("!H", n))
    else:
        header.append(0x80 | 127)
        header.extend(struct.pack("!Q", n))
    header.extend(mask)
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(raw))
    sock.sendall(bytes(header) + masked)

    head = recv_exact(sock, 2)
    length = head[1] & 0x7F
    if length == 126:
        length = struct.unpack("!H", recv_exact(sock, 2))[0]
    elif length == 127:
        length = struct.unpack("!Q", recv_exact(sock, 8))[0]
    data = recv_exact(sock, length)
    return json.loads(data.decode("utf-8"))


def main() -> None:
    vix_bin = sys.argv[1]
    port = free_port()
    with tempfile.TemporaryDirectory() as profile:
        p1 = subprocess.Popen([vix_bin, "--profile", profile, "serve", "--port", str(port)])
        try:
            meta = wait_version(port)
            sock = ws_connect("127.0.0.1", port, "/devtools/browser")
            ws_send_json(sock, {
                "id": 1,
                "method": "Storage.setCookies",
                "params": {"cookies": [{
                    "name": "sid",
                    "value": "python-e2e",
                    "domain": "exemplo.com",
                    "path": "/",
                    "expires": 4102444800.0,
                    "httpOnly": True,
                    "secure": True,
                    "sameSite": "Lax",
                }]},
            })
            sock.close()
        finally:
            p1.terminate()
            p1.wait(timeout=5)

        p2 = subprocess.Popen([vix_bin, "--profile", profile, "serve", "--port", str(port)])
        try:
            wait_version(port)
            sock = ws_connect("127.0.0.1", port, "/devtools/browser")
            resp = ws_send_json(sock, {"id": 2, "method": "Network.getCookies"})
            cookies = resp["result"]["cookies"]
            assert len(cookies) == 1 and cookies[0]["value"] == "python-e2e"
            assert meta["User-Agent"]
            sock.close()
            print("OK: sessao CDP persistida entre reinicios:", cookies[0]["name"])
        finally:
            p2.terminate()
            p2.wait(timeout=5)


if __name__ == "__main__":
    main()
