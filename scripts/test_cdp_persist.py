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
        buf += sock.recv(4096)
    return sock


def ws_send_json(sock: socket.socket, payload: dict) -> dict:
    raw = json.dumps(payload).encode("utf-8")
    mask = os.urandom(4)
    header = bytearray([0x81])
    n = len(raw)
    if n < 126:
        header.append(0x80 | n)
    else:
        header.append(0x80 | 126)
        header.extend(struct.pack("!H", n))
    header.extend(mask)
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(raw))
    sock.sendall(bytes(header) + masked)

    head = sock.recv(2)
    length = head[1] & 0x7F
    if length == 126:
        length = struct.unpack("!H", sock.recv(2))[0]
    data = b""
    while len(data) < length:
        data += sock.recv(length - len(data))
    return json.loads(data.decode("utf-8"))


def main() -> None:
    vix_bin = sys.argv[1]
    port = 9333
    with tempfile.TemporaryDirectory() as profile:
        p1 = subprocess.Popen([vix_bin, "--profile", profile, "serve", "--port", str(port)])
        try:
            time.sleep(0.5)
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version") as r:
                meta = json.loads(r.read().decode("utf-8"))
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
            time.sleep(0.5)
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
