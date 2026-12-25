# daemon

Created 2026-12-25. Last updated 2026-12-25.

Runs pi sessions in a background daemon, so agents keep working when the terminal closes or an SSH connection drops. You can attach to a session from any terminal, over SSH, or from Paseo and ACP editors, and detach again at any time. A browser lists the sessions and edits the settings, in the terminal and inside pi (`/daemon`). Other extensions and tools read the status and the events of all sessions through the daemon's local RPC socket.

The daemon needs no other programs. On Linux it can run under systemd, and on macOS under launchd. On Windows it can start from a logon task.

## Start

```sh
pi install marketplace:daemon
```

In pi, `/detach` moves the current conversation into the daemon and closes pi in this terminal. Open `/daemon`, press `i`, then `L`, to add the `pi-daemon` command to `PATH` (`~/.local/bin`, or `%LOCALAPPDATA%\Microsoft\WindowsApps` on Windows). The command keeps working after marketplace updates.

```sh
pi-daemon                     # browse sessions
pi-daemon new -n api -- --model anthropic/claude-sonnet-5-6
pi-daemon a api               # attach; ctrl+\ detaches
pi-daemon ls
ssh devbox -t pi-daemon a api # attach over SSH
```

## Sessions

A session is one pi process that the daemon owns, in a pseudo-terminal (`pty` sessions) or on pipes (`rpc` and `acp` sessions, see [Paseo and editors](#paseo-and-editors)). Each session keeps its pi conversation. `stop` ends pi, and `revive` starts it again with `--session <file>`, so the conversation continues. `restart` of the daemon revives the sessions that ran.

| State | Meaning |
| --- | --- |
| `starting` | pi starts, or waits for the pi that `/detach` closes |
| `idle` | pi waits for a prompt |
| `working` | pi runs a turn |
| `asking` | A tool waits for an answer, such as `ask_user_question` |
| `exited`, `failed`, `stopped` | pi ended by itself, with an error, or by a stop |
| `lost` | pi ended while no daemon ran, for example at a reboot |

States other than `starting` come from the bridge: the extension in the daemon's own pi processes reports the state, model, context use, cost, tool, and last message. A session whose pi has no daemon extension (`--no-extensions`) shows `idle` after 5 seconds and no details.

Several terminals can attach to one session. `sizePolicy` decides the terminal size: `latest` follows the terminal that typed last, `smallest` fits all. A read-only attach (`-r`) sends no input.

When a session finishes a turn, asks a question, or fails while you look at another one, attached terminals get a notice (OSC 9 or a bell, from `notify.terminal`), pi sessions show a toast (`notify.inPi`), and the desktop gets a notification (`notify.desktop`, through `notify-send` or `osascript`).

## Commands

`pi-daemon` is the `link` shim. Without it, run `pi-rust-ext daemon` from the marketplace binary directory.

| Command | Action |
| --- | --- |
| `pi-daemon` | Opens the browser |
| `new [-n NAME] [-C DIR] [-p PROMPT] [--worktree [--branch B]] [-d] [-- PI_ARGS]` | Starts pi in the daemon and attaches; `-d` stays detached. `--worktree` runs the session in a new git worktree under `worktreeDir` (default `<repo>-worktrees`) on branch `pi/<name>` |
| `attach`, `a [SESSION] [-r]` | Attaches this terminal. Without a session: the one that needs you, else the last active one. Ended sessions are revived |
| `ls [--json]` | Lists sessions |
| `send SESSION TEXT` | Sends a prompt: while pi works it steers the run. `--steer`, `--follow-up`, `--keys` (types into the terminal), `--wait`; `-` reads the text from stdin |
| `tail SESSION [-n N] [-f]` | Prints the conversation; `-f` follows it |
| `wait SESSION [--timeout SECS]` | Waits until pi is idle, asks, or ends. Exit codes: 0 idle or exited, 1 failed, 2 timeout, 3 asking |
| `stop`, `kill SESSION...` | Ends pi with SIGTERM (after 8 seconds SIGKILL), or at once |
| `revive SESSION [-d]` | Starts an ended session again |
| `rename SESSION NAME`, `rm SESSION... [-f]` | Renames; removes ended sessions (`-f` running ones too) |
| `status [--json]`, `doctor` | Shows the daemon; checks the setup |
| `start`, `shutdown`, `restart` | Starts or stops the daemon; `restart` revives the sessions that ran |
| `events [TOPIC...]` | Prints events as JSON lines |
| `config [path\|edit\|get KEY\|set KEY VALUE\|unset KEY]` | Reads or changes the settings |
| `install`, `uninstall` | Starts the daemon at login |
| `link [--dir DIR] [--name NAME]` | Adds the `pi-daemon` command |
| `run [--daemon-name N] PI_ARGS` | pi in RPC or ACP mode for Paseo and editors |

SESSION is an id, a name, or the start of either. `send`, `wait`, `tail`, and `ls --json` make the daemon scriptable: `pi-daemon new -d -n fix -p "fix the failing test" && pi-daemon wait fix`.

## Browser

`pi-daemon` and `/daemon` open the same browser. At 96 columns and more it shows the session list beside the details and the last messages of the selected session.

| Key | Action |
| --- | --- |
| `enter` | Attaches (revives an ended session). In `/daemon` inside a daemon session, moves the attached terminal to the selected session |
| `v` | Attaches read-only |
| `n` | New session: directory, name, first prompt, pi arguments, git worktree |
| `s`, `a` | Sends a prompt; aborts the run |
| `x`, `X`, `r`, `R`, `d` | Stop, kill, revive, rename, remove |
| `m` | Marks the session as seen |
| `/`, `tab` | Filters by name, id, or directory; changes the view (all, running, needs you, ended) |
| `,`, `i`, `?` | Settings, daemon, keys |

The settings page edits the config file and reloads the daemon. The daemon page starts and stops the daemon, installs the login service, and adds the `pi-daemon` command.

## In pi

- `/daemon` opens the browser in a panel; `/daemon new` opens the new-session form.
- `/detach` moves the conversation into the daemon: the daemon starts pi on the same session once this pi exited, and this terminal returns to the shell. Inside a daemon session, `/detach` detaches the attached terminals instead. pi's command-line flags, such as `-e`, do not move with the conversation, because extensions cannot read them.
- The status line shows `⧉ NAME · ctrl+\ detaches` in a daemon session, and `⧉ N running · M need you` outside one while a daemon runs (`statusLine`).

## Paseo and editors

`run` starts pi in RPC or ACP mode in the daemon and connects this process's stdin and stdout to it. Configure it where Paseo or an editor starts pi:

```sh
pi-daemon run --mode acp                       # in place of: pi --mode acp
pi-daemon run --daemon-name work --mode rpc    # reconnects to the same pi each time
```

All arguments other than `--daemon-name` go to pi. `PI_DAEMON_NAME` sets the name for clients that cannot add arguments.

- With a name, a later `run` of that name reconnects to the same pi, and revives it when it ended. The first run's pi arguments apply until the session is removed.
- Without a name, a `run` with `--session` or `--session-id` reconnects to a live session of the same mode that runs that conversation. Paseo stops pi and resumes it with `--session <file>`; the new connection then reaches the pi that kept working instead of a second pi on the same file. Other unnamed sessions stop once their connection closed and pi is not working, so editor restarts do not leave pi processes behind.
- A new connection replaces the older one of the session, such as one left behind by a dropped SSH connection. The older `run` exits with code 1 and the message `another connection took over`.
- Output that pi writes while no connection is attached is dropped, because replayed responses could match the request ids of a new client. A client that reconnects asks pi for the state: `get_state` and `get_messages` in RPC mode, `session/load` in ACP mode. In ACP mode, `session/load` ends a run that is still going, as in pi without the daemon.
- A slow client slows pi down as a pipe would; no output is lost while a client is attached.

## Settings

`<agentDir>/ext/daemon.json` (`pi-daemon config path`). Unknown keys stay in the file. An invalid file shows a warning, and the defaults apply.

| Key | Default | Meaning |
| --- | --- | --- |
| `launcher` | `auto` | How a client starts the daemon: `auto`, `systemd`, or `detach` ([Launcher](#launcher)) |
| `idleExitMinutes` | `10` | The daemon exits after this many minutes without sessions and clients; `0` never. A daemon started by the login service stays |
| `idleStopMinutes` | `0` | Stops sessions idle and unattached this long; `0` never |
| `restart` | `never` | `on-failure` restarts pi after a crash, up to 5 times in 10 minutes |
| `detachKey` | `ctrl+\` | The key that detaches an attached terminal: `ctrl+\`, `ctrl+]`, `ctrl+^`, `ctrl+_`, or `ctrl+<letter>` |
| `sizePolicy` | `latest` | `latest` or `smallest` |
| `notify.inPi` | `true` | Toasts in other attached pi sessions |
| `notify.terminal` | `auto` | `auto` (OSC 9 in terminals known to show it), `osc`, `bell`, or `off` |
| `notify.desktop` | `false` | Desktop notifications |
| `statusLine` | `true` | The status line in pi |
| `keepEnded` | `50` | Ended sessions kept in the list |
| `piBin` | | The pi program; default `PI_BIN`, else `pi` on `PATH` |
| `defaultArgs` | `[]` | pi arguments before each session's own |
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

`install` writes a systemd user unit (`~/.config/systemd/user/pi-daemon-<hash>.service`), a launchd agent (`~/Library/LaunchAgents/dev.pi-rust.daemon.<hash>.plist`), or a Windows logon task (`pi daemon <hash>`). The service runs a shim in the state directory that reads the current binary path from the marketplace manifest, so updates do not break it. On Windows the logon task opens a console window for a moment while it starts the daemon. `doctor` reports lingering and `KillUserProcesses`.

## Security

The daemon listens on no network port. Connect from other machines through SSH.

- Unix: a socket in the state directory (mode 0700; the socket 0600). The daemon accepts only peers whose user id, from the operating system, is the daemon's. Paths too long for a socket use `/tmp/pi-daemon-<uid>/<hash>.sock` in a 0700 directory.
- Windows: a named pipe `\\.\pipe\pi-daemon-<hash>` with an owner-only ACL. Clients also present the token from `<state>/token`.
- The bridge of each session proves itself with a session token from pi's environment and its parent pid, so a nested pi or another process cannot report for the session.
- Session environments live in the daemon's memory, are given only to pi, and are never stored or returned.

## For extensions and tools

Extensions in a daemon session use `pi.events`:

- `daemon:info` arrives at start: `{ session, name, daemon }`, or `{ session: null }` outside the daemon.
- `daemon:meta` `{ key, text, color? }` puts a badge on the session in the browser and in `ls`; `text: null` removes it. `color` is a theme token (`accent`, `success`, `warning`, `error`, `muted`) or `#rrggbb`.

Other programs connect to the socket (`status` shows it). Messages are JSON-RPC 2.0, one per line. The first request is `hello`:

```json
{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocol":1,"mode":"rpc","client":{"name":"my-tool","version":"1.0","pid":123}}}
```

On Windows, `params.token` carries the token. In a daemon session, `PI_DAEMON_SOCKET` holds the socket path and `PI_DAEMON_SESSION` the session id.

| Method | Params | Result |
| --- | --- | --- |
| `daemon.info`, `daemon.shutdown`, `daemon.reloadConfig` | | Daemon info |
| `sessions.list`, `sessions.get` | `{ id }` | Session info: state, attention, pid, pi session id and file, clients, status, meta |
| `sessions.create` | `{ cwd, name?, args?, prompt?, kind?, worktree? }` | Session info |
| `sessions.revive`, `sessions.stop`, `sessions.kill`, `sessions.remove` | `{ id, force? }` | Session info |
| `sessions.rename` | `{ id, name }` | Session info |
| `sessions.send` | `{ id, text, mode? }`: `auto`, `steer`, `followUp`, `keys` | `{ via }` |
| `sessions.abort`, `sessions.markSeen`, `sessions.detachClients` | `{ id }` | |
| `sessions.transcript` | `{ id, limit? }` | Messages |
| `sessions.setMeta` | `{ id, key, text?, color? }` | |
| `sessions.switch` | `{ id, to }` | Moves the terminals attached to `id` to `to` |
| `events.subscribe` | `{ topics }`: topic prefixes | Then `event` notifications |
| `events.publish` | `{ topic, session?, data }`; topics start with `ext.` | |

Within a daemon session, `id` defaults to the session itself. Topics: `session.created`, `session.updated` (with the full session info), `session.exited`, `session.removed`, `attention` (`done`, `input`, or `error`), `client.attached`, `client.detached`, `daemon.shutdown`, `events.lagged`, and `ext.*`. An `event` notification carries `{ topic, session, at, data }`.

Attach connections (`mode: attach`) switch to binary frames after the `hello` answer: a kind byte (1 output, 2 input, 3 resize, 4 control JSON), a 4-byte big-endian length, then the payload.

## Paths

- State: `<agentDir>/ext/daemon/`, or `PI_DAEMON_DIR`: `sessions.json`, `token`, `daemon.lock`, `daemon.log` (rotated at 1 MB), and the socket.
- Settings: `<agentDir>/ext/daemon.json`.

## Limits

- `/detach` does not carry pi's command-line flags.
- In RPC and ACP mode, output while no client is attached is dropped.
- A session whose pi runs without the daemon extension has no state beyond running and ended.
- Windows has no desktop notifications.

## Tests

`cargo test -p pi-ext-daemon` runs:

- Unit tests: start arguments for new and revived sessions, `run` argument parsing, settings edits, detach keys in legacy, kitty, and `modifyOtherKeys` input, the terminal mode tracker, frames read across cancelled reads, the bridge's event reports, session order, and the browser's keys and layout at several widths.
- Unix tests of the example binary with a scripted pi in a temp state directory (`launcher: detach`): a session that stops and revives on the same conversation, a daemon restart, `run` for RPC and ACP with a transient session, reconnects by name and by conversation, and connection take-over.
- e2e tests with the real pi (`PI_BIN`) and the mock model: the bridge reports a terminal session, `send --wait` reaches pi, `tail` prints the conversation, and `run` serves RPC. They skip without a pi binary.
