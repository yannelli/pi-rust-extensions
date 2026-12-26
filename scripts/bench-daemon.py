#!/usr/bin/env python3
"""Compare builds of pi and of the daemon extension on Linux. Takes about a minute.

    python3 scripts/bench-daemon.py before=PI,PI_RUST_EXT after=PI,PI_RUST_EXT

Every round runs each case once per build in a random order, so a busy machine affects all builds.
The report gives medians and, against the first build, the change with a 95% bootstrap interval.
Use release builds. No network and no model: a loopback server answers prompts, and a small script
stands in for pi where only the daemon is measured.
"""
import argparse
import json
import os
import pty
import random
import re
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CATALOG = Path(__file__).resolve().parent.parent / "marketplace.json"
AGENTS = 5
RELAY_BYTES = 32 << 20
FAKE_PI = f"""#!{sys.executable} -IS
import os, tty
tty.setraw(0)
line = b"\\x1b[32mPASS\\x1b[0m src/module.rs  tests::case ... ok   \\r\\n"
block = line * (65536 // len(line))
os.write(1, b"ready")
while key := os.read(0, 1):
    if key != b"!":
        os.write(1, key)
        continue
    left = {RELAY_BYTES}
    while left > 0:
        left -= os.write(1, block)
    os.write(1, b"END")
"""


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        for delta, finish in (({"role": "assistant", "content": "ok"}, None), ({}, "stop")):
            choice = {"index": 0, "delta": delta, "finish_reason": finish}
            data = {"id": "x", "object": "chat.completion.chunk", "model": "m", "choices": [choice]}
            self.wfile.write(f"data: {json.dumps(data)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


def resident_mib(pid):
    status = Path(f"/proc/{pid}/status").read_text()
    return int(re.search(r"^VmRSS:\s+(\d+)", status, re.M)[1]) / 1024


def cpu_ms(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) * 1000 / os.sysconf("SC_CLK_TCK")


def children(pid):
    tasks = Path(f"/proc/{pid}/task").glob("*/children")
    return [int(child) for task in tasks for child in task.read_text().split()]


class Terminal:
    """One attach connection to a daemon session."""

    def __init__(self, build, session):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(20)
        self.socket.connect(str(build.state / "daemon.sock"))
        self.file = self.socket.makefile("rb", buffering=1 << 16)
        attach = {"session": session, "cols": 100, "rows": 30}
        build.hello(self.socket, mode="attach", attach=attach)
        reply = json.loads(self.file.readline())
        assert "error" not in reply, reply

    def type(self, data):
        self.socket.sendall(b"\x02" + len(data).to_bytes(4, "big") + data)

    def read_until(self, end):
        tail = b""
        while not tail.endswith(end):
            head = self.file.read(5)
            payload = self.file.read(int.from_bytes(head[1:], "big"))
            if head[0] == 1:
                tail = (tail + payload)[-64:]


class Direct:
    """The stand-in for pi on a pseudo-terminal of this script, without a daemon."""

    def __init__(self, program):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.execv(program, [str(program)])
        self.read_until(b"ready")

    def type(self, data):
        os.write(self.fd, data)

    def read_until(self, end):
        tail = b""
        while not tail.endswith(end):
            tail = (tail + os.read(self.fd, 1 << 16))[-64:]


class Build:
    def __init__(self, spec, root, port):
        self.label, files = spec.split("=", 1)
        self.pi, self.ext = (str(Path(f).resolve()) for f in files.split(","))
        self.root = root / self.label
        self.state = self.root / "daemon"
        entry = next(e for e in json.loads(CATALOG.read_text())["extensions"] if e["name"] == "daemon")
        native = {"native": [{"command": self.ext, "args": ["daemon"], "env": {}}], "cli": entry["cli"]}
        model = {"id": "m", "contextWindow": 100000, "maxTokens": 1000}
        provider = {"baseUrl": f"http://127.0.0.1:{port}/v1", "api": "openai-completions"}
        provider |= {"apiKey": "none", "models": [model]}
        settings = {"defaultProvider": "mock", "defaultModel": "m", "quietStartup": True}
        self.write("pkg/package.json", {"name": "bench", "version": "1.0.0", "pi": native})
        for agent, packages in (("plain", []), ("daemon-ext", [str(self.root / "pkg")])):
            self.write(f"{agent}/models.json", {"providers": {"mock": provider}})
            self.write(f"{agent}/settings.json", settings | {"packages": packages})
        fake = self.root / "fake-pi"
        fake.write_text(FAKE_PI)
        fake.chmod(0o755)
        self.write("daemon-ext/ext/daemon.json", {"launcher": "detach", "piBin": str(fake)})
        (self.root / "work").mkdir()
        self.list = [self.ext, "daemon", "agents", "ls", "--json"]

    def write(self, name, value):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(value))

    def popen(self, args, agent="plain", **options):
        env = {"HOME": str(self.root), "PATH": os.environ["PATH"], "PI_OFFLINE": "1"}
        env |= {"PI_CODING_AGENT_DIR": str(self.root / agent), "PI_DAEMON_DIR": str(self.state)}
        return subprocess.Popen(args, env=env, cwd=self.root / "work", **options)

    def run(self, args, agent="plain"):
        """Wall time in ms and peak memory in MiB of one command."""
        quiet = subprocess.DEVNULL
        start = time.perf_counter()
        child = self.popen(args, agent, stdin=quiet, stdout=quiet, stderr=quiet)
        _, status, usage = os.wait4(child.pid, 0)
        wall = (time.perf_counter() - start) * 1000
        child.returncode = os.waitstatus_to_exitcode(status)
        assert child.returncode == 0, (args, child.returncode)
        return wall, usage.ru_maxrss / 1024

    def rpc_start(self, agent):
        """Time in ms until `pi --mode rpc` answers, and memory in MiB of pi and its extension."""
        pipe = subprocess.PIPE
        start = time.perf_counter()
        child = self.popen([self.pi, "--mode", "rpc", "--no-session"], agent, stdin=pipe, stdout=pipe)
        child.stdin.write(b'{"id":"1","type":"get_state"}\n')
        child.stdin.flush()
        while json.loads(child.stdout.readline()).get("type") != "response":
            pass
        wall = (time.perf_counter() - start) * 1000
        time.sleep(0.05)
        extension = sum(resident_mib(pid) for pid in children(child.pid))
        memory = resident_mib(child.pid)
        child.stdin.close()
        child.wait()
        return wall, memory, extension

    def hello(self, stream, **params):
        client = {"name": "bench", "version": "1", "pid": os.getpid()}
        self.request(stream, "hello", {"protocol": 1, "client": client, **params})

    @staticmethod
    def request(stream, method, params):
        stream.sendall(json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode() + b"\n")

    def call(self, method, params):
        with socket.socket(socket.AF_UNIX) as stream:
            stream.connect(str(self.state / "daemon.sock"))
            reader = stream.makefile("rb")
            self.hello(stream, mode="rpc")
            reader.readline()
            self.request(stream, method, params)
            reply = json.loads(reader.readline())
            assert "error" not in reply, reply
            return reply["result"]

    def start_daemon(self):
        self.run([self.ext, "daemon", "start"], "daemon-ext")
        self.pid = self.call("daemon.info", {})["pid"]
        self.empty_mib = resident_mib(self.pid)
        for n in range(AGENTS):
            self.call("sessions.create", {"cwd": str(self.root / "work"), "name": f"agent-{n}"})
        quiet = subprocess.DEVNULL
        if self.popen(self.list, "daemon-ext", stdout=quiet, stderr=quiet).wait() != 0:
            self.list.remove("agents")
        time.sleep(1)  # the agents switch their terminals to raw mode
        self.terminal = Terminal(self, "agent-0")


def typing_us(terminal):
    times = []
    for _ in range(100):
        start = time.perf_counter()
        terminal.type(b"k")
        terminal.read_until(b"k")
        times.append((time.perf_counter() - start) * 1e6)
    return statistics.median(times)


def relay_ms(terminal):
    start = time.perf_counter()
    terminal.type(b"!")
    terminal.read_until(b"END")
    return (time.perf_counter() - start) * 1000


def attach_ms(build):
    start = time.perf_counter()
    terminal = Terminal(build, "agent-1")
    terminal.socket.close()
    return (time.perf_counter() - start) * 1000


def relay(build):
    cpu = cpu_ms(build.pid)
    wall = relay_ms(build.terminal)
    return wall, cpu_ms(build.pid) - cpu


CASES = {
    "pi --version (ms)": lambda b: b.run([b.pi, "--version"])[0],
    "pi --help (ms)": lambda b: b.run([b.pi, "--help"])[0],
    ("pi -p, one answer (ms)", "pi -p, peak memory (MiB)"): lambda b: b.run([b.pi, "-p", "--no-session", "hi"]),
    ("pi --mode rpc, ready (ms)", "pi --mode rpc, memory (MiB)", None): lambda b: b.rpc_start("plain"),
    ("with the extension, ready (ms)", None, "extension in pi, memory (MiB)"): lambda b: b.rpc_start("daemon-ext"),
    "list 5 agents (ms)": lambda b: b.run(b.list, "daemon-ext")[0],
    "attach (ms)": attach_ms,
    "key to echo (us)": lambda b: typing_us(b.terminal),
    ("relay 32 MiB (ms)", "daemon CPU of the relay (ms)"): relay,
}


def interval(base, other):
    """95% bootstrap interval of the median change in percent over paired rounds."""
    ratios = [(b / a - 1) * 100 for a, b in zip(base, other)]
    draws = sorted(statistics.median(random.choices(ratios, k=len(ratios))) for _ in range(2000))
    return statistics.median(ratios), draws[50], draws[1949]


def report(builds, results):
    base, *others = builds
    head = ["Measure", *(b.label for b in builds), *(f"{b.label} vs {base.label}" for b in others)]
    print("| " + " | ".join(head) + " |")
    print("| --- |" + " ---: |" * (len(head) - 1))
    cases = [name for names in CASES for name in ([names] if isinstance(names, str) else names) if name]
    for name in dict.fromkeys(cases + [name for _, name in results]):
        rows = [results[b.label, name] for b in builds]
        cells = [f"{statistics.median(row):.1f}" for row in rows]
        for row in rows[1:]:
            if len(row) < 2 or not all(rows[0]):
                cells.append("")
                continue
            change, low, high = interval(rows[0], row)
            cells.append(f"{change:+.1f}% ({low:+.1f} to {high:+.1f})")
        print(f"| {name} | " + " | ".join(cells) + " |")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("builds", nargs="+", metavar="LABEL=PI,PI_RUST_EXT")
    parser.add_argument("--rounds", type=int, default=25)
    args = parser.parse_args()
    model = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    results = {}

    def record(build, names, values):
        names, values = (names, values) if isinstance(names, tuple) else ((names,), (values,))
        for name, value in zip(names, values):
            if name:
                results.setdefault((build.label, name), []).append(value)

    with tempfile.TemporaryDirectory(prefix="pid-") as tmp:
        builds = [Build(spec, Path(tmp), model.server_port) for spec in args.builds]
        direct = Direct(builds[0].root / "fake-pi")
        try:
            for build in builds:
                build.start_daemon()
            for round_ in range(args.rounds + 1):
                for names, case in random.sample(list(CASES.items()), len(CASES)):
                    for build in random.sample(builds, len(builds)):
                        values = case(build)
                        if round_ > 0:  # the first round warms up
                            record(build, names, values)
            busy = {b.label: cpu_ms(b.pid) for b in builds}
            time.sleep(10)
            for build in builds:
                record(build, "daemon, no agents, memory (MiB)", build.empty_mib)
                record(build, "daemon, 5 agents, after the relays (MiB)", resident_mib(build.pid))
                record(build, "daemon, 5 idle agents, CPU in 10 s (ms)", cpu_ms(build.pid) - busy[build.label])
            plain = [(relay_ms(direct), typing_us(direct)) for _ in range(5)]
        finally:
            os.kill(direct.pid, signal.SIGKILL)
            for build in builds:
                if hasattr(build, "pid"):
                    build.call("daemon.shutdown", {})
        report(builds, results)
        wall, echo = (statistics.median(column) for column in zip(*plain))
        print(f"\nWithout a daemon: relay {wall:.1f} ms, key to echo {echo:.1f} us.")


if __name__ == "__main__":
    main()
