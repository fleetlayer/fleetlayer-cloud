"""A customer's machine's helpers, in its container: a stand-in Claude Code session and the by-hand key pins.

  laptop.py session <id> <title> <cwd>   register a Claude Code session as Claude Code does, with a messaging socket;
                                         every frame it gets is appended to <cwd>/received.jsonl. Runs until killed.
  laptop.py pins <me> < fleet.json       anchor every other node's keys in known-keys.json, as a sign-in service's
                                         check would have (BY HAND: a cell has none, sc-10769).
"""
import base64, hashlib, json, os, socket, sys, threading, time

home = os.environ["HOME"]


def write_private(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(text)


def session(sid, title, cwd):
    os.makedirs(cwd, exist_ok=True)
    sock_path = os.path.join(home, f"{title}.sock")
    pid = os.getpid()
    reg = {"pid": pid, "sessionId": sid, "cwd": cwd, "name": title, "peerProtocol": 1, "messagingSocketPath": sock_path}
    sessions = os.path.join(home, ".claude/sessions")
    write_private(os.path.join(sessions, f"{pid}.json"), json.dumps(reg))
    digest = hashlib.sha256(sock_path.encode()).hexdigest()
    write_private(os.path.join(sessions, f"{pid}.{digest}.key"), json.dumps({"peerToken": "t"}))
    if os.path.exists(sock_path):
        os.unlink(sock_path)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(sock_path)
    srv.listen(8)

    def serve(conn):
        with conn, open(os.path.join(cwd, "received.jsonl"), "a") as out:
            for line in conn.makefile():
                out.write(line if line.endswith("\n") else line + "\n")
                out.flush()

    while True:
        conn, _ = srv.accept()
        threading.Thread(target=serve, args=(conn,), daemon=True).start()


def fingerprint(sign_key):
    raw = base64.urlsafe_b64decode(sign_key + "=" * (-len(sign_key) % 4))
    d = hashlib.sha256(raw).digest()[:16]
    return "SHA256:" + ":".join(d[i:i + 2].hex() for i in range(0, 16, 2))


def pins(me):
    fleet = json.load(sys.stdin)
    now = int(time.time())
    out = {}
    for n in fleet.get("nodes", []):
        if n.get("name") == me or not all(isinstance(n.get(k), str) for k in ("signKey", "pqPublicKey", "publicKey")):
            continue
        out[n["name"]] = {"x25519": n["publicKey"], "pq": n["pqPublicKey"], "pq_seen": now,
                          "anchored": {"checked": now, "binding_at": now, "issuer": "https://sign-in.staging.test",
                                       "key": fingerprint(n["signKey"])}}
    write_private(os.path.join(home, ".local/state/fleetlayer/known-keys.json"), json.dumps(out))
    print(" ".join(sorted(out)))


if __name__ == "__main__":
    if sys.argv[1] == "session":
        session(*sys.argv[2:5])
    elif sys.argv[1] == "pins":
        pins(sys.argv[2])
    else:
        sys.exit(__doc__)
