#!/usr/bin/env python3
"""Offline and LittleSkin account CLI checks against a local mock Yggdrasil service.

    python3 tools/accounts_e2e.py --launcher launcher/target/debug/horizon-launcher

The launcher runs in a fresh temporary home with no real keychain, and the mock server uses
loopback HTTP (accepted for a local Yggdrasil test server). No real account, password or token
is used.
"""
import argparse
import base64
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import threading
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PROFILE_ID = "a" * 32
PROFILE_NAME = "MockPlayer"
PASSWORD = "not-a-real-password"


class Failed(Exception):
    pass


class Service(BaseHTTPRequestHandler):
    requests = []

    def log_message(self, *_):
        pass

    def reply(self, status, value):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        Service.requests.append(("GET", self.path))
        if self.path == "/api/yggdrasil":
            return self.reply(200, {
                "meta": {"serverName": "Mock"},
                "skinDomains": ["littleskin.cn"],
                "signaturePublickey": "",
            })
        if self.path == f"/api/yggdrasil/sessionserver/session/minecraft/profile/{PROFILE_ID}":
            value = base64.b64encode(json.dumps({
                "textures": {"SKIN": {"url": "https://littleskin.cn/texture/mock"}},
            }).encode()).decode()
            return self.reply(200, {
                "id": PROFILE_ID,
                "name": PROFILE_NAME,
                "properties": [{"name": "textures", "value": value}],
            })
        self.reply(404, {})

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length) or b"{}")
        Service.requests.append(("POST", self.path))
        if self.path == "/api/yggdrasil/authserver/authenticate":
            if body.get("username") != "mock@example.org" or body.get("password") != PASSWORD:
                return self.reply(403, {"error": "ForbiddenOperationException"})
            return self.reply(200, {
                "accessToken": "mock-access-token",
                "clientToken": body.get("clientToken"),
                "availableProfiles": [{"id": PROFILE_ID, "name": PROFILE_NAME}],
                "selectedProfile": {"id": PROFILE_ID, "name": PROFILE_NAME},
            })
        if self.path == "/api/yggdrasil/authserver/invalidate":
            return self.reply(204, {})
        self.reply(404, {})


def run(launcher, env, *args, stdin=None):
    done = subprocess.run(
        [str(launcher), *args], env=env, input=stdin, text=True,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120,
    )
    if done.returncode != 0:
        raise Failed(f"{' '.join(args)}: exit {done.returncode}: {done.stderr.strip()}")
    return done.stdout


def accounts(launcher, env):
    text = run(launcher, env, "account", "list", "--json")
    return json.loads(text)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--launcher", required=True, help="horizon-launcher binary")
    args = parser.parse_args()
    launcher = Path(args.launcher).resolve()

    service = ThreadingHTTPServer(("127.0.0.1", 0), Service)
    threading.Thread(target=service.serve_forever, daemon=True).start()
    root = f"http://127.0.0.1:{service.server_port}/api/yggdrasil"

    work = Path(tempfile.mkdtemp(prefix="horizon-accounts-e2e-"))
    home = work / "home"
    home.mkdir()
    env = os.environ.copy()
    env.update({
        "HOME": str(home),
        "HORIZON_HOME": str(work / "horizon"),
        "HORIZON_LAUNCHER_HOME": str(work / "launcher"),
        "XDG_DATA_HOME": str(work / "data"),
        "XDG_CONFIG_HOME": str(work / "config"),
        "HORIZON_LAUNCHER_TRASH": str(work / "trash"),
        "HORIZON_LAUNCHER_CLIPBOARD": str(work / "clipboard"),
        "HORIZON_LAUNCHER_DESKTOP": str(work / "desktop"),
        "HORIZON_LAUNCHER_NO_SELF_UPDATE": "1",
        "HORIZON_NO_AUDIO": "1",
    })

    run(launcher, env, "account", "sign-in", "--offline", "Alex", "--json")
    data = accounts(launcher, env)
    offline = [a for a in data["accounts"] if a["provider"] == "offline"]
    if len(offline) != 1 or offline[0]["uuid"] != "36532b5ec4423dbba24cc7e55d0f979a":
        raise Failed(f"offline account: {data}")
    if not offline[0]["can_play"]:
        raise Failed(f"offline account cannot play: {offline[0]}")

    pwd = run(
        launcher, env, "account", "sign-in", "--yggdrasil", "--server", root,
        "--username", "mock@example.org", "--password-stdin", "--json",
        stdin=PASSWORD + "\n",
    )
    signed = json.loads(pwd)
    if signed.get("uuid") != PROFILE_ID or signed.get("auth_server") != root:
        raise Failed(f"LittleSkin sign-in: {signed}")
    data = accounts(launcher, env)
    ygg = [a for a in data["accounts"] if a["provider"] == "yggdrasil"]
    if len(ygg) != 1 or ygg[0]["name"] != PROFILE_NAME or not ygg[0]["can_play"]:
        raise Failed(f"LittleSkin account: {data}")
    if any(PASSWORD in json.dumps(a) or "mock-access-token" in json.dumps(a) for a in data["accounts"]):
        raise Failed("a password or token appeared in account output")

    run(launcher, env, "account", "sign-out", PROFILE_ID)
    data = accounts(launcher, env)
    if any(a["provider"] == "yggdrasil" for a in data["accounts"]):
        raise Failed("LittleSkin sign-out left the account")
    if ("POST", "/api/yggdrasil/authserver/invalidate") not in Service.requests:
        raise Failed("sign-out did not invalidate the token")
    service.shutdown()
    print("accounts e2e: ok")


if __name__ == "__main__":
    try:
        main()
    except Failed as error:
        print(f"accounts e2e: {error}", file=sys.stderr)
        sys.exit(1)
