# daemon

Created 2026-12-25. Last updated 2026-12-27.

Runs pi agents in the background, so they keep working when the terminal closes or an SSH connection drops. `pi agents` shows them all, and you can open one from any terminal, over SSH, or from Paseo and ACP editors, and leave it again at any time. Other extensions and tools read the status and the events of all agents through the daemon's local RPC socket.

The daemon needs no other programs, and it starts when an agent needs it. On Linux it can run under systemd, and on macOS under launchd. On Windows it can start from a logon task.

## Start

```sh
pi install marketplace:daemon

pi agents                       # show the agents; type a task to start one
pi --bg "fix the failing test"  # start an agent in the background
pi attach fix                   # open it; ctrl+z leaves it running
ssh devbox -t pi attach fix     # open it over SSH
```

In pi, press `←` on an empty prompt to see the agents. `/background` moves the current conversation to the background, and `/daemon` shows the daemon's settings.

The `pi agents`, `pi attach`, and `pi daemon` commands need a pi with [shell commands from extensions](https://github.com/yannelli/pi-rust/blob/main/docs/extensions/native-protocol.md#shell-commands). After installation, check for `agents` under `Extension Commands` in `pi --help`. If it is missing, see [Older pi versions](#older-pi-versions).

## Agents view

`pi agents` in a terminal, `←` on an empty prompt, and `/agents` in pi open the same view. Agents are grouped by what they need: Pinned, Needs input, Working, and Completed. `✻` marks a pi that runs, `∙` one that ended. The list stays when the daemon stops or the machine reboots, and opening an ended agent continues its conversation.

The input at the bottom takes a task, and `enter` starts an agent with it in the current directory. The view stays open, so you can start several.

| Key | Action |
| --- | --- |
| `↑`, `↓`, `pgup`, `pgdn` | Moves through the list or scrolls the shortcuts |
| `enter`, `→` | Opens the selected agent or previews it if it has no terminal. An ended agent restarts with its conversation. With text in the input, `enter` starts an agent |
| `ctrl+o` | Starts an agent with the text and opens it |
| `space` | Peeks at the selected agent: its last messages, or its question. `enter` then sends the text as a reply |
| `ctrl+x` | Stops the agent. Pressed again within 2 seconds, or on an ended agent, removes it from the list |
| `ctrl+r`, `ctrl+t` | Renames; pins to the top |
| `ctrl+s`, `ctrl+f` | Groups by state or by directory; finds by name or directory |
| `ctrl+j`, `\` `enter` | New line |
| `?` | Shows the keyboard shortcuts |
| `esc` | Goes back one step. From the list, returns to the conversation or leaves `pi agents` |
| `ctrl+d` | Returns to the shell from any mode. Foreground pi asks before closing. Background agents keep running |
| `ctrl+c` twice | Leaves the view from an empty input |

These inputs set where and how new agents start:

| Input | Effect |
| --- | --- |
| `@DIR task` | Starts this agent in another directory |
| `/cwd DIR`, `/model MODEL` | Directory and model of the next agents |
| `/worktree [BRANCH \| off]` | Each next agent gets its own git worktree under `worktreeDir` (default `<repo>-worktrees`), on branch `pi/<name>` or on `BRANCH` |
| `/args ARGS` | pi arguments of the next agents |
| `/stop`, `/abort` | In a reply: stops the agent, or only its run |

## In an open agent

An open agent is pi itself, so all keys and commands of pi work.

- `←` on an empty prompt shows the agents view in this terminal, and `esc` there returns to the agent.
- `ctrl+z` (not on Windows) and `detachKey` leave the agent running and return to where you opened it from.
- Several terminals can show one agent. `sizePolicy` decides the terminal size: `latest` follows the terminal that typed last, `smallest` fits all. `pi attach -r` sends no input.

When an agent finishes a turn, asks a question, or fails while you look at something else, open terminals get a notice (OSC 9 or a bell, from `notify.terminal`), other open agents show a toast (`notify.inPi`), and the desktop gets a notification (`notify.desktop`, through `notify-send` or `osascript`).

## In any pi

These work in pi's terminal interface; RPC and ACP clients see only `/background`.

- `←` on an empty prompt and `/agents` open the agents view in a panel. Opening an agent there moves the current conversation to the background and gives this terminal to the agent.
- With the [`subagents`](../subagents/README.md) extension, `/agents` stays that extension's panel, and its Background tab opens the agents view.
- `/background [PROMPT]` moves the conversation to the background and returns to the shell. With a prompt, the agent goes on with it. While pi works, it asks whether to wait for the run or stop it. In an empty conversation, `/background TASK` starts a new agent. In an agent, it leaves the agent running.
- `/daemon` shows the daemon's state and settings.
- The status line shows `⧉ 1 needs input · 2 working · ← agents` while agents run (`statusLine`).

pi's command-line flags, such as `-e`, do not move with the conversation, because extensions cannot read them. A conversation that pi does not save (`--no-session`) cannot move.

## Commands

| Command | Action |
| --- | --- |
| `pi agents` | Opens the agents view; without a terminal, prints the list |
| `pi --bg "TASK"` | Starts an agent in the background. pi's options, such as `--model`, go to the agent |
| `pi attach [AGENT] [-r]` | Opens an agent in this terminal. Without a name: the one that needs you, else the last active one |
| `pi logs AGENT [-n N] [-f]` | Prints the conversation; `-f` follows it |
| `pi stop AGENT... [--now]` | Ends pi with SIGTERM (after 8 seconds SIGKILL), or at once |
| `pi respawn AGENT...`, `--all` | Starts agents again with their conversations |
| `pi rm AGENT... [-f]` | Removes ended agents from the list (`-f` running ones too). The conversation file stays |
| `pi agents ls [--json] [--cwd DIR]` | Lists the agents |
| `pi agents new [TASK] [-n NAME] [-C DIR] [--worktree[=BRANCH]] [-d] [-- PI_ARGS]` | Starts an agent and opens it; `-d` stays in the background |
| `pi agents send AGENT TEXT` | Sends a prompt: while pi works it steers the run. `--steer`, `--follow-up`, `--keys` (types into the terminal), `--wait`; `-` reads the text from stdin |
| `pi agents wait AGENT [--timeout SECS]` | Waits until pi is idle, asks, or ends. Exit codes: 0 idle or exited, 1 failed, 2 timeout, 3 asking |
| `pi agents rename AGENT NAME`, `pin AGENT`, `unpin AGENT` | Renames, pins |
| `pi daemon` | Opens the settings; without a terminal, prints the status |
| `pi daemon status [--json]`, `logs [-n N] [-f]`, `doctor` | Shows the daemon or its log; checks the setup |
| `pi daemon start`, `stop`, `restart`, `run` | Starts or stops the daemon; [`restart`](#restarting-the-daemon) applies an update; `run` keeps it in this terminal |
| `pi daemon install`, `uninstall` | Starts the daemon at login |
| `pi daemon config [path\|edit\|get KEY\|set KEY VALUE\|unset KEY]` | Reads or changes the settings |
| `pi daemon events [TOPIC...]` | Prints events as JSON lines |
| `pi --mode rpc\|acp --daemon[=NAME]` | pi in the daemon for [Paseo and editors](#paseo-and-editors) |

AGENT is an id, a name, or the start of either. `send`, `wait`, `logs`, and `ls --json` make agents scriptable:

```sh
pi agents new -d -n fix "fix the failing test" && pi agents wait fix && pi logs fix -n 1
```

### Older pi versions

On older versions of pi, `/agents`, `/background`, and `/daemon` still work inside pi. The `←` shortcut and terminal handoff require an updated pi. In a shell, use the marketplace binary: `pi-rust-ext daemon agents` for `pi agents` (`agents attach` for `pi attach`), and `pi-rust-ext daemon` for `pi daemon`.

## States

An agent is one pi process that the daemon owns, in a pseudo-terminal (`pty` sessions) or on pipes (`rpc` and `acp` sessions). The RPC calls it a session.

| State | Meaning |
| --- | --- |
| `starting` | pi starts, or waits for the pi that gives its conversation up |
| `idle` | pi waits for a prompt |
| `working` | pi runs a turn |
| `asking` | A tool waits for an answer, such as `ask_user_question` |
| `exited`, `failed`, `stopped` | pi ended by itself, with an error, or by a stop |
| `lost` | pi ended while no daemon ran, for example at a reboot |

States other than `starting` come from the extension in the daemon's own pi processes, which reports the state, model, context use, cost, tool, and last message. An agent whose pi has no daemon extension (`--no-extensions`) shows `idle` after 5 seconds and no details.

## Paseo and editors

`--daemon` starts pi in RPC or ACP mode in the daemon and connects this process's stdin and stdout to it. Configure it where Paseo or an editor starts pi:

```sh
pi --mode acp --daemon          # in place of: pi --mode acp
pi --mode rpc --daemon=work     # reconnects to the same pi each time
```

All other arguments go to pi. `PI_DAEMON_NAME` sets the name for clients that cannot add arguments.

- With a name, a later start with that name reconnects to the same pi, and starts it again when it ended. The first start's pi arguments apply until the agent is removed.
- Without a name, a start with `--session` or `--session-id` reconnects to a live agent of the same mode that runs that conversation. Paseo stops pi and resumes it with `--session <file>`; the new connection then reaches the pi that kept working instead of a second pi on the same file. When that pi is already stopping, the new connection waits for its exit and starts the conversation again. Other unnamed agents stop once their connection closed and pi is not working, so editor restarts do not leave pi processes behind.
- A new connection replaces the older one of the agent, such as one left behind by a dropped SSH connection. The older process exits with code 1 and the message `another connection took over`.
- Output that pi writes while no connection is attached is dropped, because replayed responses could match the request ids of a new client. A client that reconnects asks pi for the state: `get_state` and `get_messages` in RPC mode, `session/load` in ACP mode. In ACP mode, `session/load` ends a run that is still going, as in pi without the daemon.
- A slow client slows pi down as a pipe would; no output is lost while a client is attached.

### macOS folder access

macOS asks each app for access to `~/Desktop`, `~/Documents`, `~/Downloads`, and similar folders. A daemon that the login service started has its own access, not the access of the app that asked for the agent. This also affects a worktree stored elsewhere when its main repository is in one of these folders, because git reads the main repository.

- When the daemon cannot read the folder, it does not start pi there. The error names the folder.
- An unnamed `--daemon` start then runs pi without the daemon, with the access of the app that started it. That pi stops with its connection.
- To keep agents there in the daemon, allow `pi` in System Settings > Privacy & Security > Full Disk Access. `pi daemon doctor` in the folder shows whether the daemon can read it.

### Files the daemon cannot see

A client that runs as a systemd service with `PrivateTmp` has its own `/tmp`. Files that it passes to pi there, such as Paseo's `--extension`, do not exist for a daemon that the login service started.

- The client sends the absolute paths in pi's arguments. When the daemon cannot see one, it does not start pi, and the error names the file.
- An unnamed `--daemon` start then runs pi without the daemon, as for [macOS folder access](#macos-folder-access).
- To keep these agents in the daemon, give the client's service a `TMPDIR` that both can read, such as `Environment=TMPDIR=/home/me/.paseo/tmp` in a drop-in for its unit.

## Settings

`<agentDir>/ext/daemon.json` (`pi daemon config path`). `/daemon` in pi and `pi daemon` in a terminal edit it and reload the daemon. Unknown keys stay in the file. An invalid file shows a warning, and the defaults apply.

| Key | Default | Meaning |
| --- | --- | --- |
| `launcher` | `auto` | How a client starts the daemon: `auto`, `systemd`, or `detach` ([Launcher](#launcher)) |
| `idleExitMinutes` | `10` | The daemon exits after this many minutes without running agents and clients; `0` never. A daemon started by the login service stays |
| `idleStopMinutes` | `0` | Stops agents idle and not open for this long; `0` never |
| `restart` | `never` | `on-failure` restarts pi after a crash, up to 5 times in 10 minutes. Unnamed `--daemon` agents are not restarted |
| `detachKey` | `ctrl+\` | Also leaves an open agent running, besides `ctrl+z`: `ctrl+\`, `ctrl+]`, `ctrl+^`, `ctrl+_`, or `ctrl+<letter>` |
| `leftArrow` | `true` | `←` on an empty prompt shows the agents view |
| `sizePolicy` | `latest` | `latest` or `smallest` |
| `notify.inPi` | `true` | Toasts in the other open agents |
| `notify.terminal` | `auto` | `auto` (OSC 9 in terminals known to show it), `osc`, `bell`, or `off` |
| `notify.desktop` | `false` | Desktop notifications |
| `statusLine` | `true` | The status line in pi |
| `keepEnded` | `50` | Ended agents kept in the list; unnamed `--daemon` agents are dropped first, and none in its first 20 seconds |
| `piBin` | | The pi program of new agents; default `PI_BIN`, else the pi that started the command, else `pi` on `PATH` |
| `defaultArgs` | `[]` | pi arguments before each agent's own |
| `worktreeDir` | | Where `--worktree` creates worktrees |
| `hooks` | `[]` | Commands for events, see below |

```json
{
  "hooks": [
    { "on": ["attention"], "command": ["ntfy", "publish", "pi", "{name}: {summary}"], "timeoutSecs": 10 }
  ]
}
```

A hook runs its command for each event whose topic starts with one of `on` (default `attention`). Arguments may contain `{id}`, `{name}`, `{state}`, `{kind}`, `{summary}`, `{cwd}`, and `{topic}`; the event JSON arrives on stdin. The daemon kills a hook after `timeoutSecs`.

## Launcher

A client that finds no daemon starts one. With `launcher: auto`:

1. The login service, when installed (Linux and macOS).
2. `systemd-run --user`, when the user's systemd runs and lingering is on (`loginctl enable-linger`). Without lingering, systemd stops user services at the last logout, which a detached process survives.
3. A detached process (`setsid` on Unix; `DETACHED_PROCESS` and a new process group on Windows).

When systemd-run fails, the client falls back to a detached process and writes the reason to the log.

`pi daemon install` writes a systemd user unit (`~/.config/systemd/user/pi-daemon-<hash>.service`), a launchd agent (`~/Library/LaunchAgents/dev.pi-rust.daemon.<hash>.plist`), or a Windows logon task (`pi daemon <hash>`). The service runs `pi daemon run`, and pi finds the installed extension, so updates of either do not break it. On Windows the logon task opens a console window for a moment while it starts the daemon. `pi daemon doctor` reports lingering and `KillUserProcesses`.

## Restarting the daemon

On Linux and macOS, `pi daemon restart` replaces the running daemon without restarting pi. The daemon and its agents keep their process IDs. Attached terminals, Paseo, editors, and event subscribers stay connected. A newer installed daemon client can also trigger this update when it connects.

Check `pi daemon status --json` for `handover` (supported), `reloads`, `reloadedAt`, and `reloadedFrom`. If the daemon cannot prepare the handover or run the replacement, it resumes the current sessions and reports the error.

On Windows or with a daemon too old to hand over, `restart` stops the daemon and starts it again. It reopens running, non-transient agents with their conversations. Clients disconnect and transient sessions end.

## Security

The daemon listens on no network port. Connect from other machines through SSH.

- Unix: a socket in the state directory (mode 0700; the socket 0600). The daemon accepts only peers whose user id, from the operating system, is the daemon's. Paths too long for a socket use `/tmp/pi-daemon-<uid>/<hash>.sock` in a 0700 directory.
- Windows: a named pipe `\\.\pipe\pi-daemon-<hash>` with an owner-only ACL. Clients also present the token from `<state>/token`.
- The bridge of each session proves itself with a session token from pi's environment and its parent pid, so a nested pi or another process cannot report for the session.
- Session environments are not saved in `sessions.json` or returned to clients. During a live restart the daemon passes them to its replacement through a private file unlinked before the first write.

## For extensions and tools

Extensions in a daemon session use `pi.events`:

- `daemon:info` arrives at start: `{ session, name, daemon }`, or `{ session: null }` outside the daemon.
- `daemon:meta` `{ key, text, color? }` puts a badge on the agent in the agents view and in `pi agents ls`; `text: null` removes it. `color` is a theme token (`accent`, `success`, `warning`, `error`, `muted`) or `#rrggbb`.
- `daemon:agents` (no fields) opens the agents view, in any pi with this extension. The subagents extension uses it for its Background tab.

Other programs connect to the socket (`pi daemon status` shows it). Messages are JSON-RPC 2.0, one per line. The first request is `hello`:

```json
{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocol":1,"mode":"rpc","client":{"name":"my-tool","version":"1.0","pid":123}}}
```

On Windows, `params.token` carries the token. In a daemon session, `PI_DAEMON_SOCKET` holds the socket path and `PI_DAEMON_SESSION` the session id.

| Method | Params | Result |
| --- | --- | --- |
| `daemon.info`, `daemon.shutdown`, `daemon.reloadConfig` | | Daemon info |
| `daemon.handover` | `{ exe? }` (absolute path, defaults to the running program) | `{ accepted, from, pid }`. Subscribe to `daemon.` first for `daemon.reloaded` or `daemon.handoverFailed` |
| `daemon.access` | `{ path }` | `{ error }`: `null` when the daemon can read `path` and its git directories |
| `sessions.list`, `sessions.get` | `{ id }` | Session info: state, attention, pid, pi session id and file, clients, status, meta |
| `sessions.create` | `{ cwd, name?, args?, files?, prompt?, kind?, worktree?, waitPid? }`. With `waitPid`, pi starts once that process exited. `files`: absolute paths in `args` that the client can see | Session info |
| `sessions.revive`, `sessions.stop`, `sessions.kill`, `sessions.remove` | `{ id, force? }` | Session info |
| `sessions.rename`, `sessions.pin` | `{ id, name }`, `{ id, pinned? }` | Session info |
| `sessions.send` | `{ id, text, mode?, env? }`: `auto`, `steer`, `followUp`, `keys`. With `env`, an ended session starts again with the text as its prompt | `{ via }` |
| `sessions.abort`, `sessions.markSeen`, `sessions.detachClients` | `{ id }` | |
| `sessions.transcript` | `{ id, limit? }` | Messages |
| `sessions.setMeta` | `{ id, key, text?, color? }` | |
| `sessions.switch` | `{ id, to }` | Moves the terminals attached to `id` to `to` |
| `sessions.released` | `{ id }` | Starts a session created with `waitPid` before that process exits |
| `sessions.showAgents` | `{ id }` | The terminal of `id` that was used last shows the agents view |
| `events.subscribe` | `{ topics }`: topic prefixes | Then `event` notifications |
| `events.publish` | `{ topic, session?, data }`; topics start with `ext.` | |

On macOS, `sessions.create`, `sessions.revive`, and a `sessions.send` that starts pi again fail with code `-32017` when the daemon cannot read the session's folder ([macOS folder access](#macos-folder-access)). `sessions.create` also fails with that code when the daemon cannot see a path in `files` ([Files the daemon cannot see](#files-the-daemon-cannot-see)). The daemon closes a connection that falls 64 MB behind in reading its messages.

Within a daemon session, `id` defaults to the session itself. Topics: `session.created`, `session.updated` (with the full session info), `session.exited`, `session.removed`, `attention` (`done`, `input`, or `error`), `client.attached`, `client.detached`, `daemon.shutdown`, `daemon.reloaded`, `daemon.handoverFailed`, `events.lagged`, and `ext.*`. An `event` notification carries `{ topic, session, at, data }`.

Attach connections (`mode: attach`) switch to binary frames after the `hello` answer: a kind byte (1 output, 2 input, 3 resize, 4 control JSON), a 4-byte big-endian length, then the payload.

## Paths

- State: `<agentDir>/ext/daemon/`, or `PI_DAEMON_DIR`: `sessions.json`, `token`, `daemon.lock`, `daemon.log` (rotated at 1 MB), and the socket.
- Settings: `<agentDir>/ext/daemon.json`.

## Limits

- Moving a conversation does not carry pi's command-line flags.
- In RPC and ACP mode, output while no client is attached is dropped.
- An agent whose pi runs without the daemon extension has no state beyond running and ended.
- Windows has no `ctrl+z` and no desktop notifications.
- On Windows, the `pi.cmd` that npm 11 or 12 writes starts as `node.exe` with pi's script. Other `.cmd` and `.bat` programs, and a `node` on `PATH` that isn't an `.exe`, run through cmd.exe, which can't take a prompt with a line break.

## Tests

`cargo test -p pi-ext-daemon` runs:

- Unit tests: start arguments for new and respawned agents, `--daemon` argument parsing, settings edits, the leave keys in legacy, kitty, and `modifyOtherKeys` input, the terminal mode tracker, frames read across cancelled reads, the bridge's event reports, groups and names, and the keys and layout of the agents view and the settings at several widths.
- Unix tests of the example binary with a scripted pi in a temp state directory (`launcher: detach`): `--bg` and its pi options, stop and respawn on the same conversation, a conversation that starts once its pi gave it up, live restarts, installed updates, failed handovers, `--daemon` for RPC and ACP, reconnects by name and by conversation, and connection take-over.
- e2e tests with the real pi (`PI_BIN`) and the mock model: the bridge reports a terminal agent and one started with a prompt, `send --wait` reaches pi, `logs` prints the conversation, and `--daemon` serves RPC. They skip without a pi binary.
