#!/usr/bin/env bash
# Uses an isolated state folder and a linked checkout. Python 3 enables the real-terminal checks.
set -eu
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_VIEW LBO_PLAIN LBO_RENDER_ROLES NO_COLOR LBO_SKILL_DIR
SKILL=$(cd "$(dirname "$0")/.." && pwd)
L=$SKILL/scripts/lbo.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export LBO_HOME=$T/state LBO_NO_UPDATE_CHECK=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=terminal GIT_AUTHOR_EMAIL=terminal@example.com
export GIT_COMMITTER_NAME=$GIT_AUTHOR_NAME GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL
export CLAUDE_CONFIG_DIR=$T/claude CODEX_HOME=$T/codex
fail() { echo "FAIL terminal: $*" >&2; exit 1; }

git init -q "$T/project"
cd "$T/project"
git commit -qm test --allow-empty
git worktree add -qd "$T/linked" HEAD
dash=$("$L" dash --once)
[[ $dash == 'not initialized:'* && ! -e "$LBO_HOME" ]] || fail 'dash initialized the project'
"$L" roles > /dev/null
[ ! -e "$LBO_HOME" ] || fail 'roles initialized the project'
S=$("$L" path)
jq '.feature.id = "R01" | .feature.gate = "WORK" | .feature.path = "serial"' "$S/board.json" > "$T/board.json"
mv "$T/board.json" "$S/board.json"
cat > "$S/backlog.json" <<'JSON'
{"items":[{"id":"R01","status":"ACTIVE","size":"M","tags":["security"],"title":"Read the same project title from its linked worktree"},
  {"id":"R02","status":"DONE","title":"Keep report metrics with their labels","result":{"tasks":3,"retries":1,"blocked":0,"fix_rounds":1,"human_stops":0,"sessions":2,"quota_pct":20}}]}
JSON
cat > "$T/released-roles" <<'TEXT'
item: R01  size: M  tags: security
analyst        yes        t2/high  (rule: always)
architect      no         t3/high  (rule: large)
validator      no         t2/medium  (rule: large)
diagnostician  on failure t2/high  (rule: on_fail)
security       yes        t2/high  (rule: tagged)
performance    no         t2/high  (rule: tagged)
docs           no         t1/low  (rule: off)
TEXT
cd "$T/linked"
"$L" roles R01 > "$T/roles"
diff -u "$T/released-roles" "$T/roles" || fail 'roles in a pipe changed'
LBO_VIEW=1 "$L" roles R01 > "$T/view"
grep -q 'Read the same project title' "$T/view" && grep -Eq 'worker +for every requirement +sonnet +gpt' "$T/view" || fail 'formatted roles lost the title or model metadata'
LBO_VIEW=1 "$L" status > "$T/view"
grep -q '^Now .*Read the same project title' "$T/view" || fail 'formatted status lost the title in a linked worktree'
"$L" dash < /dev/null > "$T/dash"
[ "$(grep -c '^lbo dash' "$T/dash")" = 1 ] && ! grep -q $'\033' "$T/dash" || fail 'dash should print one plain snapshot into a pipe'
if "$L" dash 0 > /dev/null 2>&1; then fail 'dash accepted a zero refresh interval'; fi
"$L" help add > "$T/help"
grep -q '/lbo add' "$T/help" && grep -q '\$lbo add' "$T/help" || fail 'help lost a skill invocation'

if command -v python3 >/dev/null && tput -T xterm-256color smcup >/dev/null 2>&1; then
  python3 - "$L" "$T/released-roles" <<'PY'
import errno
import fcntl
import os
import pty
import re
import select
import signal
import struct
import sys
import termios
import time

command, released_roles = sys.argv[1:]


def terminal(*args, action=None, term="xterm-256color", no_color=False, plain=False):
    pid, fd = pty.fork()
    if pid == 0:
        fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 46, 0, 0))
        env = dict(os.environ, TERM=term)
        if no_color:
            env["NO_COLOR"] = "1"
        if plain:
            env["LBO_PLAIN"] = "1"
        os.execve(command, [command, *args], env)
    data = b""
    sent = False
    deadline = time.monotonic() + 20
    try:
        while time.monotonic() < deadline:
            if not select.select([fd], [], [], 0.1)[0]:
                continue
            try:
                chunk = os.read(fd, 8192)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                break
            if not chunk:
                break
            data += chunk
            frames = data.count(b"lbo dash")
            if action and not sent and frames >= (2 if action == "quit" else 1):
                if action == "quit":
                    os.write(fd, b"q")
                else:
                    os.kill(pid, signal.SIGTERM)
                sent = True
        else:
            os.kill(pid, signal.SIGKILL)
            raise AssertionError(f"{args} did not exit: {data!r}")
    finally:
        os.close(fd)
        _, status = os.waitpid(pid, 0)
    assert os.WIFEXITED(status) and os.WEXITSTATUS(status) == (143 if action == "terminate" else 0), (args, data)
    return data.replace(b"\r\n", b"\n")


def visible(data):
    return re.sub(rb"\x1b\[[0-9;]*m", b"", data).decode()


roles = terminal("roles", "R01", no_color=True)
assert b"\x1b" not in roles and b"Claude sonnet" in roles and b"Codex gpt-6.2-sol" in roles, roles
assert max(map(len, visible(roles).splitlines())) <= 46, roles
with open(released_roles, "rb") as reference:
    assert terminal("roles", "R01", plain=True) == reference.read()
status = terminal("status")
assert b"\x1b[" in status and "Read the same project title" in visible(status), status
assert max(map(len, visible(status).splitlines())) <= 46, status
report = terminal("report", no_color=True)
assert b"3 tasks" in report and b"quota 20%" in report and b"Keep report metrics" in report, report
assert max(map(len, visible(report).splitlines())) <= 46, report
assert b"\x1b" not in terminal("dash", term="dumb"), "TERM=dumb dash should be a plain snapshot"
assert b"\x1b" not in terminal("dash", "--once", no_color=True), "NO_COLOR snapshot should be plain"
for action in ("quit", "terminate"):
    frame = terminal("dash", "1", action=action)
    assert frame.count(b"\x1b[?1049h") == frame.count(b"\x1b[?1049l") == 1, frame
    assert b"\x1b[2J" not in frame and b"\x1b[3J" not in frame, frame
PY
  # What was decided in the person's name: asked one by one in a terminal, and by lbo-loop before it starts work.
  cat > "$T/worker" <<X
#!/bin/sh
echo worked >> "$T/worked"; exec "$L" loop "done" finished
X
  chmod +x "$T/worker"; export LBO_CMD="$T/worker" LBO_POLL_S=1
  python3 - "$L" "$SKILL/scripts/loop.sh" "$S" "$T/worked" <<'PY'
import json
import os
import pty
import select
import subprocess
import sys
import time

lbo, loop, state, worked = sys.argv[1:]
log = os.path.join(state, "decisions.jsonl")


def given():
    def one(at, name, **more):
        return {"at": at, "id": name, "req": "R02", "question": f"question of {name}?", "decision": "APPROVE", "why": "a reason", "by": "decider", "limit": "none", "tip": "1" * 40, **more}
    critical = {"level": "critical", "by": "judge", "judge": "codex top", "same_provider": False}
    with open(log, "w") as file:
        for entry in (one(1, "R02-name"), one(2, "R02-color"), one(3, "R02-files", risk="it could do damage: x", **critical), one(4, "R02-testdiff", risk="it could lose data: y", **critical)):
            file.write(json.dumps(entry) + "\n")
    if os.path.exists(worked):
        os.remove(worked)
    subprocess.run([lbo, "loop", "run", "again"], check=True, capture_output=True)


def decided():
    with open(log) as file:
        return {entry["id"]: entry for entry in map(json.loads, file)}


def talk(command, answers, **env):
    """Runs it in a terminal; each answer is typed when the next question is there. What it printed."""
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(command[0], command, dict(os.environ, **env))
    data, asked, deadline = b"", 0, time.monotonic() + 40
    try:
        while time.monotonic() < deadline:
            if not select.select([fd], [], [], 0.1)[0]:
                continue
            try:
                chunk = os.read(fd, 8192)
            except OSError:
                break
            if not chunk:
                break
            data += chunk
            if data.count(b"s = later: ") > asked:
                if asked < len(answers):
                    assert not os.path.exists(worked), "a session began before the questions were over"
                    os.write(fd, answers[asked].encode() + b"\n")
                asked += 1
        else:
            os.kill(pid, 9)
            raise AssertionError(f"{command} did not exit: {data!r}")
    finally:
        os.close(fd)
        _, status = os.waitpid(pid, 0)
    assert os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0, (command, status, data)
    return data.decode().replace("\r\n", "\n")


given()
said = talk([lbo, "review"], ["", "call it blue", "s"])
assert said.index("question of R02-testdiff?") < said.index("question of R02-files?") < said.index("Low risk:"), said  # the riskiest first
now = decided()
assert now["R02-testdiff"]["by"] == "person" and now["R02-testdiff"]["why"] == "accepted the suggestion", now
assert now["R02-files"]["decision"] == "CHANGE: call it blue" and "your answer waits as a request" in said, said
assert now["R02-name"]["by"] == now["R02-color"]["by"] == "decider", now

given()
pid, fd = pty.fork()
if pid == 0:
    os.execve(lbo, [lbo, "exec", "x", "true; npm publish --x"], dict(os.environ))
text = b""
while True:
    try:
        part = os.read(fd, 8192)
    except OSError:
        break
    if not part:
        break
    text += part
assert os.waitpid(pid, 0)[1] != 0 and b"not confirmed yet: R02-files, R02-testdiff" in text.replace(b"R02-testdiff, R02-files", b"R02-files, R02-testdiff"), text

said = talk([lbo, "review"], ["s", "s", ""])
now = decided()
assert now["R02-testdiff"]["by"] == now["R02-files"]["by"] == "judge" and now["R02-name"]["by"] == now["R02-color"]["by"] == "person", now

given()
said = talk([loop, "claude", "2"], ["", "", ""], LBO_ASK_S="20")
assert all(entry["by"] == "person" for entry in decided().values()) and os.path.exists(worked), said

given()
began = time.monotonic()
said = talk([loop, "claude", "2"], [], LBO_ASK_S="1")  # nobody answers
assert "later: lbo review shows them again" in said and os.path.exists(worked) and time.monotonic() - began < 20, said
assert decided()["R02-testdiff"]["by"] == "judge", said
PY
else
  echo 'skip pseudo-terminal checks: Python 3 and xterm terminfo required'
fi
echo 'ok   terminal output'
