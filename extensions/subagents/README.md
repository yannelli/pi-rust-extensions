# pi-ext-subagents

Created 2026-10-30. Last updated 2026-12-26.

Runs tasks in child pi processes. Four built-in agents: `explore` (read-only search), `build` (full tools), `advisor` (read-only review with a recommendation), and `general-purpose` (full tools; unknown agent types fall back to it). You can change them, add your own, and install agents from pi packages. Runs go in the foreground, the background, in parallel, on schedules, and in scripted workflows. A status bar, a fleet roster, and a live observer show them in the TUI. Run it with `pi-rust-ext subagents`. Simplified from `pi-subagents`.

- [Tool `subagent`](#tool-subagent): start, inspect, read, steer, stop, resume, and move runs
- [Runs and pools](#runs-and-pools): queues, background and foreground limits, the handoff, batched notices
- [Agent files](#agent-files): every profile key; [Packages](#package-agents-and-workflows)
- [Isolation, memory, skills, and context](#isolation-memory-skills-and-context)
- [Turn limits](#turn-limits), [Verification and structured output](#verification-and-structured-output)
- [Nested delegation](#nested-delegation), [Model resolution and scope](#agent-types-models-and-the-model-scope)
- [Workflows](#workflows), [Schedules](#schedules), [`@` mentions](#-mentions)
- [TUI](#tui): status bar, fleet, observer, completion boxes, `/agents`, [Settings](#settings)
- [Todo and Todo Tree](#todo-and-todo-tree), [RPC, ACP, and Paseo](#rpc-acp-and-paseo)
- [Event bus and RPC](#event-bus-and-rpc), [Print mode](#print-mode), [Config](#config)

## Tool `subagent`

| Param | Use |
| --- | --- |
| `action` | Omit it to run `task` or `tasks`. `list` (agents), `status` (all runs, or one by `id`), `output` (a run's whole answer, in pages), `steer` (`id`, `message`), `stop` (`id`), `resume` (`id`, `task` or `message`), `background` (`id`, else the waiting foreground call), `schedules`, `unschedule` (`id`). |
| `agent` | Agent type, matched without case (`Explore`, `general_purpose`, or a unique prefix such as `adv`). Default `explore`. |
| `task` | The full task. The child does not see the parent conversation unless `fork` is set. |
| `tasks` | `[{ agent?, task, ...options }]`: tasks that run in parallel. Each task takes the options below; a call-level option applies to tasks that do not set it. |
| `async` | `true` runs in the background: the tool returns the run ids at once and the results arrive as one `subagent-notify` message. Default: the agent's `background`, else `asyncByDefault`. |
| `model` | `provider/id`, or a short name (`sonnet`, `gpt 5.5`) resolved among the models pi can use now. `name:level` also sets the thinking level. |
| `thinking` | `off`, `minimal`, `low`, `medium`, `high`, `xhigh`, or `max`. |
| `handle` | The run's name for `@` mentions and `id` arguments, such as `auth-review`. Default `<agent>-<n>`. |
| `cwd` | Child working directory, relative to the session cwd. A path that resolves outside the session cwd is refused. |
| `fork` | Start with a copy of this conversation. |
| `worktree` | Run in a git worktree on a branch of its own (with `worktrees` on). |
| `verify` | A command that must pass after the run, or `{ command, retries, timeoutSecs }`. |
| `schema` | A JSON Schema the final answer must match. |
| `maxTurns` | The turn limit of this run. |
| `todoId` | Positive integer. Assign the child a task and its descendants on the shared [Todo Tree](../todo-tree/README.md) board. |
| `resume` | The id or handle of a finished run to continue with `task` or `message`. |
| `schedule` | Start the run later: `{ cron \| every \| in \| at, maxRuns?, name? }`. See [Schedules](#schedules). |
| `id`, `message`, `offset`, `limit` | For the actions. |

`id` arguments take a run id or a handle, with or without `@`. `toolSpec: "compact"` (the default) keeps the schema short; `"full"` describes every field. With `scheduling: false` the schema has no `schedule`; with `worktrees: false` it has no `worktree`. With `blockMainSpawn: true` the main session's model cannot start runs (the user still can, with `@` mentions, commands, and the fleet); `status`, `output`, `steer`, and `stop` still work.

Foreground runs send `tool.update` with each child tool call and the tail of the child's text. The result `details` is `{ mode, runId?, results, runs }`:

- `mode`: `single` for a `task` call, `parallel` for a `tasks` call. `runId`: the run id of a `single` call.
- `results`: one row `{ index, agent, exitCode?, success, sessionFile }` per finished run. `success` is `true` for a completed run only. `exitCode` is absent when the child did not exit by itself.
- `runs`: `[{ id, handle, agent, task, status, background, model, thinking, turns, tools, usage, nestedUsage, totalUsage, contextTokens, children, output, structured, exitCode, durationMs, sessionFile, cwd, worktree, verify, limit, notes, resumedFrom, workflow }]`. `status` is `queued`, `running`, `completed`, `failed`, or `cancelled`.
- An `async` call returns `results: []`, `asyncId` (the first run id), and `asyncDir` (the first run's directory).
- A foreground `tasks` call also returns `status: "batch"` and `children: [{ id, name, agent, task, status, sessionFile }]` (one per run, `name` is the agent name) when every run wrote its session file. An `async` call never returns them.
- A foreground call whose runs moved to the background returns `movedToBackground` with their ids.

The result text ends with notes in brackets when something differs from what was asked: a fallback agent, a matched model, a model outside the scope, a turn limit that stopped the run, the worktree branch, or skills that were not found.

These are the fields of the `pi-subagents` result, so Paseo links each `subagent` call with `agent` and `task` and no `action` to its child and shows the child session. `status` and `children` are the batch fields of the `edxeth/pi-subagents` result, so Paseo also shows each child of a foreground `tasks` call. Paseo reads the arguments as the model sent them, so the schema does not list `action: "run"`. A call with `action: "run"` still runs: the extension removes the action in `prepareArguments`, before pi validates the call. An abort of the tool call kills the child's process group; on Windows, `taskkill /T /F` ends the child's process tree. On shutdown the extension cancels the runs of its own process and waits up to 1.4 seconds, so the group gets SIGKILL 1 second after SIGTERM. Detached background runs go on.

### Reading, steering, and resuming

- `list` flags unavailable pinned models and includes the reason in `details.agents[].modelError`. A model error names the task number and agent. No tasks start until all models resolve. Set `model` on the affected task to override its pin.
- `output` returns the whole answer of a run, 20,000 characters at a time (`offset`, `limit`), with its structured value in `details.structured`. It also finds finished runs of earlier pi sessions from their run directories.
- `steer` writes the message to the run's mailbox. The child reads it after its current tool call and gets it as steering (`<steering from="...">`), without a restart. A queued run reads it when it starts. A finished run answers "use action resume".
- `resume` starts a new run that continues the finished run's session file with `task` or `message`. Omitting both sends `Continue.` Conflicting values are rejected. It keeps the agent, the model, the working directory or worktree, and the handle. Only the agent that started a run can resume it.
- `background` moves a waiting foreground run to the background (see [the handoff](#the-handoff)).

## Runs and pools

Every run is queued first and starts when its pool has room:

- Background runs share `maxBackground` slots (default 10) per session. The slots are `<agentDir>/ext/subagents/slots/<session id>/<n>.lock`, held with a file lock by the process that runs the child, so detached runners, several pi processes on one session, and a crashed holder (its lock is released) all count right.
- Foreground runs share `maxForeground` (default 4; the old key `maxParallel` still works) in the process, in order of arrival.

A queued run shows `◌` in the status bar and fleet. `stop` removes it from the queue.

### The handoff

`alt+h`, `/agents bg [id]`, `b` in the fleet or observer, the tool's `background` action, and RPC `runs.background` move a foreground run to the background while it works. The child process, its session, its worktree, and the turn it is in go on unchanged. The waiting tool call returns at once (it names the moved runs), and the run's result arrives later with the other background notices.

### Completion notices

Finished background runs are reported in one `subagent-notify` message (`deliverAs: followUp`, `triggerTurn: true`). Runs that end within `batchMs` (default 1500 ms) of each other, across calls and across detached runners, go out together as `Background tasks completed (N):`. After delivery the extension emits `agent:wake` on `pi.events`, which ends a running `sleep` of the `timers` extension. In the TUI the message draws as [completion boxes](#completion-boxes).

## Todo Tree assignments

Use `{"agent":"build","task":"Implement the CLI","todoId":7}` to assign task 7. A parallel call can mix assigned and unassigned tasks. Before starting any run, the extension checks the session board, each requested task, and each agent's tool policy. The parent must have `todo_tree` active, or `todo` with `overrideTodo` enabled in `<agentDir>/ext/todo-tree.json`. The child's tools must allow that name. The default `explore` and `advisor` lists use the active Todo Tree name for assigned runs. An explicit `tools` list replaces that default. `disallowedTools` still applies.

Assigned children can use `subagent` when their tool policy allows it, as can agents with `delegate` (see [Nested delegation](#nested-delegation)). To allow delegation in a `tools` list, include `subagent`, `Agent` or `Task`. To turn it off for an agent with all tools, use `disallowedTools: subagent` (`Agent` and `Task` also block delegation). Assigned children must supply a `todoId` for every task they delegate. Each ID must be strictly below their assigned task. A deleted task, a move outside the inherited scope, or a replaced board invalidates the assignment.

## Child process

`<pi> --mode json -p --session <session file> [--model <m>] [--thinking <t>] [--tools <list> | --no-tools | --exclude-tools <list>] [--no-extensions [--extension <source>...]] [--no-mcp] (--append-system-prompt | --system-prompt) <prompt> [--max-turns <n>] [--max-cost <usd>] [--output-schema <file>] [extraArgs] -- <task>`, in the run's working directory.

- Model and thinking level: the call override, else the agent's `model`, else the model of the run that is resumed, else the parent session's current model. When neither the call nor the agent sets a model, the child also gets the parent's thinking level, unless the agent or call sets one. An inherited thinking mode becomes its effort: `ultra` and `ultracode` become `xhigh`, and `persistent` becomes `max`; a thinking level that the agent or call sets stays as it is.
- The system prompt: the agent's prompt, then its memory, its preloaded skills, and its delegation rules.
- `--max-turns` is the turn limit plus the grace turns (see [Turn limits](#turn-limits)).
- The pi binary: config `piBin`, else `$PI_BIN`, else the parent process when its file name starts with `pi`, else `pi` on `PATH`.
- Env: `PI_TODO_SCOPE=<run id>`, `PI_SUBAGENT_RUN_ID=<run id>`, `PI_SUBAGENT_AGENT=<name>`, `PI_SUBAGENT_HANDLE=<handle>`, `PI_SUBAGENT_DEPTH=<depth>`, and with `messaging` on, `PI_SUBAGENT_PARENT=<parent address>`. A delegating agent also gets `PI_SUBAGENT_MAX_DEPTH`, `PI_SUBAGENT_ALLOWED`, and `PI_SUBAGENT_MAX_CHILDREN`. With a cache retention, `PI_CACHE_RETENTION=short|long`. An agent with a `tools` list also gets `agent_message`.
- Assigned foreground and background runs also get `PI_TODO_TREE_SESSION` (the original session ID), `PI_TODO_TREE_ROOTS` (the chain of assigned IDs, for example `4,7`), and `PI_TODO_TREE_EPOCH` (the board epoch).
- Todo scopes: each successful child `todo` or `todo_tree` tool result is sent on the `pi.events` channel `todo:scope` as `{ scope, label, status, state }`, with `status` `running`, `completed`, `failed`, or `cancelled` and `state` the child's todo `details` (or `null`). The `todo` extension shows these scopes.
- Lifecycle: `subagents:start` `{ agentId, agentType }` when a run starts and `subagents:stop` `{ agentId, agentType, status, lastAssistantMessage }` when it ends, on `pi.events`. The `hooks` extension runs SubagentStart and SubagentStop hooks from them. A process that adopts a background run after a restart sends no second `subagents:start`. See [Event bus and RPC](#event-bus-and-rpc) for the versioned events.
- A run that a run limit stopped (exit code 3) counts as completed with a partial answer. An answer that does not match `--output-schema` (exit code 4) fails the run.

## Tool `agent_message`

Sends a message between the parent session and its subagent runs. Params: `to` (`parent` from a subagent, or the id of a running run) and `message`. A subagent can also message a running sibling by its run id.

Each agent has a mailbox directory `<agentDir>/ext/subagents/mailbox/<address>/`: the session id for the parent, the run id for a run. The tool writes the message there as a JSON file with a temp-file rename. Each agent reads its mailbox every 500 ms and sends each message as a custom message `agent-message` (`deliverAs: steer`, `triggerTurn: true`), so a working agent sees it at its next step and an idle agent starts a turn. The file is removed only after pi accepts the message, so messages survive a failed send or a `/reload`. After delivery the extension emits `agent:wake`. A run removes its empty mailbox when it exits.

The config key `messaging: false` removes the tool and stops mailbox delivery.

## Run directories

Each run has the directory `<agentDir>/ext/subagents/runs/<run id>/`. The extension makes it when the run starts, and the directory must not exist yet, so two pi processes never use the same run id. The child writes its pi session to `session.jsonl` there. When a call starts runs, the extension deletes run directories last modified more than 14 days ago, except the runs of a background call that runs or waits for its notify.

An `async` call writes `<asyncDir>/status.json` when it starts and after each run ends (the runner writes it for a detached call): `{ state, steps: [{ agent, status, sessionFile }] }`. `state` is `running` until all runs end, then `complete` when all completed, `stopped` when one was cancelled, else `failed`. A step `status` is `queued`, `running`, `completed`, `failed`, or `stopped`.

The `subagent-notify` message starts with `Background task completed|failed|stopped: **<agent>** (<run id>)` for one run. For several runs it starts with `Background tasks completed (N):`, or `Background tasks failed (N):` / `Background tasks stopped (N):` with the same rules as `state`. Then for each run come `Retention-managed async directory: <run dir>` and `Session file: <file>`, then the run summary and results. Its `details` are those of the tool result.

Each run also has `meta.json` (agent, task, handle, owner, model, working directory, worktree), which `resume` and `output` read, and `schema.json` when the call set a `schema`. With `transcripts: "project"` in a trusted project, each finished run's session is also copied to `<cwd>/.pi/ext/subagents/transcripts/<run id>-<agent>.jsonl`, which does not expire.

## Background runs

Paseo stops pi when a runtime is idle for 60 minutes and when its daemon restarts or reloads: stdin EOF, then SIGTERM to pi and each descendant, then SIGKILL after 2 seconds (`taskkill /T /F` on Windows). It then resumes the session with `--session <file>`, which keeps the session id. So in a session with an id, an `async` call runs detached from pi. Without a session id, or when the runner does not start, its runs stay in the extension process and end with it, as foreground runs do. When pi does not accept the notify of such a call (for example during `/reload`), the extension retries 6 times with backoff.

1. Launch. The extension writes `<asyncDir>/call.json`: the session id and file, the mode, and each run's id, agent, task, and child command with the pi binary resolved in pi. It then runs `pi-rust-ext subagents --detach <asyncDir>`, which starts `pi-rust-ext subagents --runner <asyncDir>` and exits at once. The runner's parent is then not pi, so a kill of pi's process tree does not reach the runner or its children. On Unix the runner gets a process group of its own. On Windows it starts with `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB`, and again without the breakaway when pi's job does not allow it.
2. Runner. The runner ignores SIGHUP and starts the children in call order, each when the session has a free background slot (`maxBackground`). It runs the verification gates and wrap-up warnings of its runs, commits their worktrees, and saves their transcripts. Each child writes its events to `<run dir>/events.jsonl` and its stderr to `<run dir>/stderr.log`, files that do not depend on the runner. The runner folds the events into `<asyncDir>/run.json`, which it also rewrites every 2 seconds as a heartbeat. It keeps `status.json` current and writes `result.json` (through a rename) when all runs end. Its own errors go to `<asyncDir>/runner.log`.
3. Adoption. Every 500 ms from the session start, each extension process reads the calls of its own session id and adds their runs to its run table. The widget, `status`, `stop`, `/agents runs`, and `agent_message` then work for them, and the extension sends `todo:scope`, `subagents:stop`, and the active work block as the runs change. A process does not adopt the calls of another session. A cancel from `stop` or the runs panel writes `<asyncDir>/commands/stop-<run id>`, and the runner then stops that child.
4. One notify. When `result.json` is there, the process that holds `<asyncDir>/notify.claim` sends the `subagent-notify` message, merged with the other notices of the batch window. A claim that its holder did not refresh for 10 seconds is free. pi only queues a message that it accepts during a turn, so the extension writes `<asyncDir>/notify.done` only when the message is in the session entries. A process sends nothing for a call with `notify.done`, or for a call whose message (by `details.runs[].id`) is already in the session. So each call gets one message across restarts.
5. A stopped runner. When `run.json` has no new heartbeat for 30 seconds and there is no `result.json` (for example after `kill -9` of the runner), the extension marks the running runs failed with "the background runner stopped before the run finished", writes `status.json`, and sends one notify. The children of that runner go on until they end.

## Agent files

Built-in defaults, then the agents of installed packages, then `<agentDir>/agents/*.md`, `<agentDir>/ext/subagents/agents/*.md`, `<cwd>/.pi/agents/*.md`, and `<cwd>/.pi/ext/subagents/agents/*.md`. `<agentDir>/agents` and `.pi/agents` are the folders other pi subagent extensions use (`pi-subagents` among them), so agents written for those load here too. A later file overrides only the fields it sets. A file with a new name adds an agent. Project agents load only when the project is trusted. The format is the Claude Code agent format (YAML frontmatter and a prompt body), so `claude-marketplace` writes plugin agents here. In a git worktree without a project agents folder, the main checkout's copy of that folder applies.

```markdown
---
name: reviewer
description: Reviews a diff and lists bugs.
color: "#e5a50a"          # badge color: #rrggbb, a theme token (accent, success), or a color name
model: sonnet             # provider/id, a short name resolved among available models, or inherit
thinking: high            # off, minimal, low, medium, high, xhigh, max, or inherit (`effort` is the same key)
tools: Read, Grep, Glob   # allowlist; Claude names map to read, grep, find; `all` gives every tool
disallowedTools: Bash     # denylist: removed from the child's tools
extensions: false         # false: no pi extensions; a list: only these sources (--extension); true: all
mcp: false                # false: no MCP servers (--no-mcp)
delegate: true            # may start its own subagents
allowedAgents: [explore]  # the agent types it may start (also turns delegate on)
maxTurns: 20              # turn limit before the wrap-up warning
maxCost: 0.50             # stop at this session cost in US dollars
worktree: true            # run in a git worktree; wins over the call's worktree (`isolation: worktree` too)
fork: true                # start with a copy of the parent conversation
memory: project           # project, local, or user
skills: [review, rust]    # skills preloaded into the system prompt
systemPromptMode: append  # append (default) or replace
cacheRetention: long      # short, long, or inherit (the config cacheRetention)
background: true          # run in the background when the call has no async
enabled: false            # hide the agent and refuse runs of it
exposure: deferred        # pi-rust only: direct or deferred, see Deferred agents
---
You review code...
```

A value that does not parse (for example `thinking: huge` or `worktree: maybe`) gives one warning on stderr per file and is ignored.

### Package agents and workflows

Installed pi packages can bundle agents and [workflow scripts](#workflows). The packages are the `packages` entries of pi's `settings.json` (global, and the project's in a trusted project), found where pi installs them: `npm:` under `npm/node_modules`, `git:` and URLs under `git/<host>/<path>`, and local paths as they are. A package lists its files in `package.json` (`"pi": { "agents": ["agents"], "workflows": ["workflows/review.js"] }`, files or folders), or keeps them in `agents/*.md` and `workflows/*.js`.

- Package agents rank below the user's agent files: a user file with the same name overrides it field by field and makes it the user's agent. They show the badge `package <name>`.
- They are read-only: the `/agents` panel does not edit, rename, move, or delete them. `/agents eject <name>` copies the file to `<agentDir>/ext/subagents/agents/<name>.md`, which then overrides the package agent and can be changed.
- `packageAgents: false` and `packageWorkflows: false` turn each kind off. `packageAllow` limits them to `package` or `package/name` patterns (`*` wildcards).

### Enabling and disabling agents

`/agents disable <name>` and `/agents enable <name>` change `disabledAgents` in the global config, for built-in, custom, and package agents alike. The frontmatter key `enabled: false` does the same for one file. A disabled agent leaves the prompt section, `@` completion, and the tool's agents; a call that names it gets the `unknownAgent` behavior.

## Agent types, models, and the model scope

- Agent types match without case and without separators (`General_Purpose` is `general-purpose`), else by a unique prefix (`adv` is `advisor`). An unknown, disabled, or ambiguous type runs `general-purpose` with a note in the result (`unknownAgent: "fallback"`, the default), or fails with the list of agents (`unknownAgent: "fail"`).
- A model that is not an exact `provider/id` is matched among the models pi can use now (`ctx.modelRegistry.getAvailable`, so only configured providers): the same id, else the models whose reference and name contain every word, ranked by how well the id matches and then by newest version (`sonnet` picks `claude-sonnet-4-5` over `claude-sonnet-4`). A name that is the id of models of several providers is ambiguous; use `provider/id`. `name:level` sets the thinking level too. The Claude aliases `sonnet`, `opus`, and `haiku` in an agent file inherit the session model when no model matches. When pi does not answer, the text goes to the child as it is.
- `modelScope` is an opt-in allowlist of `provider/id` patterns with `*` (and `scoped` for pi's scoped models, `--models`). A model of the call outside the scope is an error, and a short name matches only inside the scope. A model pinned in an agent file outside the scope runs, with a warning in the result.

## Isolation, memory, skills, and context

- **Worktrees.** A run with `worktree` works in `<run dir>/worktree`, a `git worktree` on the new branch `subagent/<agent>-<run id>` from `HEAD`, in the same subdirectory as the session cwd. When it ends, the extension commits all its changes there (`subagent <agent>: <task>`, with a fallback identity when git has none) and removes the worktree directory; the branch stays with the commit. A run that changed nothing leaves no branch. The result names the branch and commit. The agent's `worktree` key wins over the call. `worktrees: false` turns them off and drops `worktree` from the schema.
- **Memory.** `memory: project` keeps the agent's notes in `<cwd>/.pi/agent-memory/<agent>/`, `local` in `<cwd>/.pi/agent-memory-local/<agent>/` (with a `.gitignore`, kept out of git), and `user` in `<agentDir>/agent-memory/<agent>/`. The first 200 lines of `MEMORY.md` go into the system prompt with instructions to keep it current. An agent without `write`, `edit`, or `bash` gets its memory read-only.
- **Skills.** `skills: [name, ...]` loads each skill's `SKILL.md` (or `<name>.md`) from `<cwd>/.pi/skills`, `<cwd>/.agents/skills` (trusted projects), `<agentDir>/skills`, then `~/.agents/skills`, and adds its body to the system prompt. Missing skills are named in the result.
- **Context fork.** `fork` (the call's, else the agent's) copies the parent's session file into the child's session, without the parent's open `subagent` call, so the child starts with the conversation so far.
- **Cache retention.** `cacheRetention` (config `inherit`, `short`, or `long`, overridden by the agent's key) sets the child's `PI_CACHE_RETENTION`. `inherit` leaves the parent's environment.

## Turn limits

By default, runs have no turn or tool-call limit. Agent tool permissions still apply.

`maxTurns` (the call's, else the agent's, else `defaultMaxTurns`; 0 is none) is a soft limit. When the child ends that many turns, it gets a wrap-up warning in its mailbox: `You used your N turns. You have G more turns before you are stopped...`, which asks for a clean final answer with what is done and what is not. The hard limit is `maxTurns + graceTurns` (default 2), passed as pi's `--max-turns`; a run that pi stops there completes with its partial answer and a note. `graceTurns: 0` sends no warning and stops at `maxTurns`.

## Verification and structured output

- `verify` runs a shell command in the run's working directory after the child completes. While it fails and retries are left (default 2), the child continues its session with the failure (`The verification command ... failed with exit code N ... Output: ...`) and the command runs again. A run that still fails is failed. The result's `verify` holds `{ command, passed, attempts, code, output }`.
- `schema` must be a valid JSON Schema (checked before the run). It goes to the child as `--output-schema`, pi asks the model for matching JSON, and the value arrives as `structured` (and as the answer text, pretty-printed).

## Nested delegation

Children cannot start subagents unless their agent opts in with `delegate: true` or `allowedAgents`, or they hold a [Todo Tree assignment](#todo-tree-assignments). A delegating child:

- gets `subagent` in its tools and a `## Delegation` section that names the types it may start, its child cap, and its depth;
- may start only `allowedAgents` (all when unset);
- may start at most `maxChildren` subagents in total (default 10, 0 is unbounded);
- stops delegating at `maxDepth` (default 2: the main session's children may start children, and those may not);
- owns its children: steering, stopping, and resuming another agent's run is refused.

The parent's view rolls up: each run's `children` lists the subagents it started (from its `subagent` results and notices), `nestedUsage` sums their tokens and cost, and `totalUsage` adds them to the run's own. The status bar, fleet, observer, and completion boxes show the totals, and the observer shows the child's transcript with its `subagent` calls.

## Workflows

The tool `subagent_workflow` runs workflow scripts: deterministic JavaScript that starts and combines agent runs. Scripts run in a sandboxed interpreter (`crates/pi-ext-script`) without files, network, clock, or randomness, so a script with the same agent answers does the same thing.

| Function | Does |
| --- | --- |
| `agent(type, task, opts?)` | Runs one subagent and waits; throws when it fails unless `opts.allowFailure`. |
| `job(type, task, opts?)` | The same run, not started, for `parallel` and `pipeline`. |
| `parallel(items)` | Starts all jobs at once; returns the results in order. |
| `pipeline(items, ...stages)` | Each item goes through the stages on its own, without a barrier between stages. |
| `verify(command)` | A gate: throws when the command fails. `sh(command)` returns `{ code, ok, output }`. |
| `validate(value, schema)` | JSON Schema problems of a value. |
| `workflow(name, input?)` | Runs a saved workflow inside this one (3 levels). |
| `log(...)` | A progress line. |

`opts` take the tool's task options: `model`, `thinking`, `schema`, `verify`, `worktree`, `maxTurns`, `handle`, `cwd`. The full reference with examples is [docs/workflows.md](docs/workflows.md).

| Param | Use |
| --- | --- |
| `action` | `run` (default), `list`, `get` (`name`), `save` (`name`, `script`, `scope`: `global` or `project`), `status` (`id`), `stop` (`id`) |
| `name` | A saved workflow, or a `.js` file path |
| `script` | A one-off script |
| `input` | The script's `input` |
| `async` | Run in the background; the result arrives as a `subagent-workflow` message |

Saved workflows are `<agentDir>/ext/subagents/workflows/*.js` and, in a trusted project, `<cwd>/.pi/ext/subagents/workflows/*.js`, plus package workflows; a project workflow hides a global one of the same name, which hides a package one. The first `//` comment lines are the description. A workflow's runs carry its id (`workflow` in the run fields), and stopping it stops them.

- `workflows`: `true` or `false` turns the tool on or off; **Workflows** in the [Settings tab](#settings) (`auto`, `on`, `off`) does the same without a reload. Unset (`auto`), it is on unless another extension has a `workflow` tool (the `workflows` extension), so the two do not compete.
- `workflowDocs`: where the script reference goes. `inline` (default) puts it in the tool description. `skill` writes the skill `subagent-workflows` to `<agentDir>/ext/subagents/skills` and points to it. `deferred` adds it as a deferred context entry that `tool_search` finds.
- `--subagent-workflow <name|file>`: in the TUI, starts the workflow in the background at startup. In print mode (`pi -p --subagent-workflow review "the PR"`), the workflow runs when the prompt arrives, with the prompt as its `input`, and the agent reports its result.

## Schedules

The tool's `schedule` starts the runs of the call later, in the background:

| Key | Fires |
| --- | --- |
| `cron` | On a 5-field cron expression in local time (`*/15 9-17 * * 1-5`; names such as `mon` and `jan`; `@daily`, `@hourly`, `@weekly`, `@monthly`, `@yearly`). When day of month and day of week are both set, either matches. |
| `every` | At an interval of at least a minute (`15m`, `1h30m`, `2d`). |
| `in` | Once, after a delay. |
| `at` | Once, at `2026-05-01 09:00`, `14:30` (today, else tomorrow), RFC 3339, or epoch milliseconds. |
| `maxRuns`, `name` | Stop after this many runs; a name for `unschedule`. |

The schedules of a session are `<agentDir>/ext/subagents/schedules/<session id>.json`. Every read and write holds a file lock on `<file>.lock` and takes the due schedules out in the same step, so two pi processes on one session never start a run twice. A schedule whose time passed while pi was not running fires once when the session loads. A file that does not parse pauses the schedules with a warning and stays as it is until you fix or remove it. `action: "schedules"` and `/agents schedules` list them with their next time; `unschedule` takes an id or name. Each start emits `schedule.fired` and, in the TUI, a notification. Time zones come from `$TZ`, `/etc/localtime`, or UTC, with daylight saving (`crates/pi-ext-clock`). `scheduling: false` removes `schedule` from the schema and stops the timers.

## `@` mentions

Typing `@` at the start of the editor completes run handles (to steer a running run, or resume a finished one) and agent types (to start one), before pi's file completions. A prompt that starts with `@name text` does not go to the main chat:

- `@<agent type> text` starts a background run of that agent with `text`.
- `@<handle> text` steers the run while it is active, and resumes it with `text` when it has finished.
- `@<handle>` alone opens the run in the observer.

The answer is a notification; the result arrives as a completion notice. `mentions` picks how the text reaches the agent:

- `model` (default): the session model turns the text into a self-contained message from the recent conversation (paths, names, decisions), out of the chat, so the main context does not grow. When the model fails, the text goes as written.
- `direct`: the text goes as written.
- `off`: no completion, and `@name` prompts go to the main chat.

`@path` mentions that name no agent or run stay with pi.

## TUI

### Status bar

Above the editor, one line per run: a spinner while it runs (`◌` queued, `✓` completed, `✗` failed, `⊘` cancelled, in the theme's accent, success, error, and warning colors), the agent in its badge color, `@handle`, the task, the tool it runs now with its argument (or `thinking`), its tokens, its context use against the model's window (`34% ctx`), `fg` for a foreground run, and its time. Finished runs stay 5 seconds. The header counts running and queued runs. `widget`: `background` (default) shows background runs, `all` foreground runs too, `off` none. `showCost` adds the cost and `showModel` the model and thinking level (both off by default).

### Fleet

Below the editor, a roster of the main session and the active runs (`◉ main │ ⠋ explore-1 │ ◌ build-2`), on with `fleet` (default) and off with `fleet: false`. `alt+a` or `/agents fleet` focuses it:

| Key | Does |
| --- | --- |
| `↑`/`↓`, `←`/`→`, `tab`, `j`/`k` | Select; the mouse wheel too |
| `enter`, a click on the selected row | Open the run in the observer |
| `s` | Steer the run |
| `b` | Move it to the background |
| `x` | Stop it |
| `r` | Resume a finished run |
| `esc`, `q` | Back to the editor |

A click selects a row. Outside fullscreen mode the fleet turns on SGR mouse reports while it has focus and turns them off when it closes.

### Observer

`enter` in the fleet, `/agents observe <id>`, or `@<handle>` opens a full-screen view of one run's conversation, from its session file: the task, the assistant's text, thinking (folded), tool calls with their arguments and output, and messages such as steering. It follows new output until you scroll and again after `end`.

| Key | Does |
| --- | --- |
| `↑`/`↓`, `j`/`k` | Select a tool call |
| `enter`, `tab` | Expand or fold the selected tool call |
| `e` | Expand or fold all |
| `pgup`/`pgdn`, `space`, `home`/`end` | Scroll; `end` follows again |
| `m` | Markdown: `off`, `assistant` (assistant text only), `all` (tool output and the task too) |
| `f` | Switch between full screen and a smaller overlay |
| `←`/`→` | The previous or next run |
| `s`, `x`, `b`, `r` | Steer, stop, move to the background, resume |
| `esc`, `q` | Close |

`markdown` sets the first mode. Markdown renders with the theme's colors (`crates/pi-ext-markdown`).

### Completion boxes

`subagent-notify` and `subagent-workflow` messages draw as one box per run in its status color, titled with the agent, handle, status, time, turns, tools, tokens, and cost, with the branch, the verification, and the first 3 lines of the answer. Expanding the message shows the whole answer.

### `/agents`

| Command | Does |
| --- | --- |
| `/agents` | The agents, runs, and settings panel (below) |
| `/agents <name>` | The form of an agent |
| `/agents runs`, `/agents list` | The runs tab; the agents as a notification |
| `/agents settings` | The Settings tab |
| `/agents fleet`, `/agents observe <run>`, `/agents bg [run]` | The fleet, the observer, the handoff |
| `/agents show <run>`, `/agents output <run> [offset]` | A run's state and answer as text |
| `/agents steer <run> <message>`, `/agents stop <run>`, `/agents resume <run> <task>` | Act on a run |
| `/agents set <key> <value> [--project]`, `/agents reset <key> [--project]` | Change or reset one setting |
| `/agents enable <name>`, `/agents disable <name>`, `/agents eject <name>` | See [Agent files](#enabling-and-disabling-agents) |
| `/agents schedules`, `/agents workflows`, `/agents help` | The schedules; the saved and running workflows; the commands |

The panel has Agents, Runs, and Settings tabs (`tab` and `shift+tab` switch). With the [daemon](../daemon/README.md) extension, a fourth tab opens Background. You can also open it with `/agents background`. Use `/agents bg` to move a foreground run to the background. The Agents tab shows the list on the left and the form of the selected agent on the right (stacked below 100 columns, where editing opens the form on its own). Each list row has the name, a source badge (`built-in`, `global`, `project`, `package <name>`, or `plugin <name>` for an agent that `claude-marketplace` staged), `✎ <scope>` when a file in that scope overrides a built-in or a lower file, the model, and the exposure. The form shows name, description, model, thinking, tools, denied tools (`disallowedTools`), max turns, prompt mode, exposure, and prompt; the other keys are set in the file (`f`). Below it are the file path, the layers, the line that the `subagents` system prompt section shows for the agent, and its recent runs.

| Where | Keys |
| --- | --- |
| List | `↑`/`↓` move, `enter` edit, `n` new (from a template or as a copy), `c` copy, `r` rename, `m` move the file between global and project, `d` delete a custom agent or reset a built-in, `f` edit the raw file, `p` edit the prompt, `u` runs of this agent, `/` search, `q` close |
| Form | `↑`/`↓` field, `enter` edit, `←`/`→` cycle thinking, prompt mode, and exposure, `x` set the field to its default (inherit, all tools, none), `p` prompt, `s` save, `esc` back to the list |
| Model | type to search the available models (fuzzy), `enter` choose; text that matches no model is used as written and resolved at each run |
| Tools | type to search, `space` toggle, `ctrl+a` toggle the shown tools, the `all tools` row inherits every tool, `enter` done |
| Runs | `↑`/`↓` select, `enter` shows the task, the tool calls, the output, and the stderr of a failed run, `c` cancel, `a` all agents, `esc` back |

Text fields are typed in the form row. The prompt and the raw file open in pi's editor, whose external editor key opens `$EDITOR`. Edits stay in the form until `s` saves them. Leaving the form with changes asks to save, discard, or keep editing. A save writes only the changed keys to the agent's top file through a temp file and a rename; a built-in or package agent without a user file asks for the scope (global or project) at the first save. Errors (an empty description, a `provider/` model without an id, a bad max turns) block the save. Warnings (unknown tools, no tools, an empty prompt, a short model name) show in the status line. The panel refuses to rename, move, or delete plugin and package agents; copy or eject them instead, or remove plugins with `/claude-plugins`.

`/agents list` shows each agent with its source, description, tools, and model as a notification. Without pi's terminal UI (RPC, ACP, Paseo), every `/agents` command answers as text; see [RPC, ACP, and Paseo](#rpc-acp-and-paseo).

### Settings

The Settings tab lists every config key in groups: Features, Display, Limits, Agents and models, Packages, and Advanced. Each row shows its value and where the value comes from (`default`, `global`, or `project`); the selected row's key, its values, its default, and a line of help show below the list.

| Key | Does |
| --- | --- |
| `↑`/`↓`, `j`/`k`, `pgup`/`pgdn`, `home`/`end` | Select a setting |
| `enter`, `space` | Toggle on/off, step a choice, or type a number or list in the row |
| `←`/`→`, `h`/`l` | Step a choice or a number back or forth |
| `e` | Type a value |
| `x`, `delete` | Reset to the default (removes the key from the file in the current scope) |
| `g` | Switch the file changes go to: global or project (trusted projects only) |
| `/` | Filter by key, label, group, or help text; `esc` clears |
| `tab`, `q` | Next tab; close |

Each change is written at once, through a temp file and a rename, and applies to the running session. Turning off **Workflows** removes `subagent_workflow` from the active tools; **Schedules** and **Worktrees** remove their options from the `subagent` schema; **Agent messages** removes `agent_message`; **Tool schema** and **Block main agent** register `subagent` again. No `/reload` is needed. Numbers are checked against their range, and a bad value keeps the row open with the reason. Without the TUI, `/agents settings` lists every key with its value and source, and `/agents set <key> <value>` changes one (`on`/`off` for toggles, a choice, a number, or a comma-separated list).

## Todo and Todo Tree

The extension works with the `todo` and `todo-tree` extensions:

- Every run gets `PI_TODO_SCOPE=<run id>`, so the child's `todo` list is a scope of the parent's `/todos` and widget. The child's `todo` and `todo_tree` results reach the parent on `todo:scope`.
- `todoId` assigns a Todo Tree task (see [Todo Tree assignments](#todo-tree-assignments)). A resumed run keeps its task unless the call names another.
- A run's todo progress (done and total leaves, and the task in progress) shows in the status bar (`☑ 1/3`, and `#7` for the assigned task), the fleet, the observer header, the completion boxes, the bus events (`todo`, `todoId`), and `state.json`.
- A child does not inherit the scope of the process that starts it: the extension removes `PI_TODO_SCOPE`, the `PI_TODO_TREE_*` assignment, and its own `PI_SUBAGENT_*` limits from the env of every child, and sets the child's own values. So an unassigned grandchild of an assigned run cannot write to its grandparent's board.

## RPC, ACP, and Paseo

In RPC mode (`pi --mode rpc`, Paseo's Pi provider) and ACP mode (`pi --mode acp`, Zed and other editors), pi has dialogs and notices but no terminal UI:

- `/agents` and its subcommands answer with a notice instead of a panel. `/agents settings`, `set`, and `reset` change the settings; `show`, `output`, `steer`, `stop`, `bg`, and `resume` act on runs. ACP clients do not list extension commands, but typed ones run.
- The status widget sends plain lines without spinner frames or clocks, and only when the work changes, so clients do not redraw every second. The fleet roster, which needs keys, is off.
- `@handle` alone answers with the run's state.
- Every result, notice, and event is the same as in the TUI.

Paseo's Pi provider shows the children of `subagent` calls from the results and messages of this extension:

- A call with `agent` and `task` is a child; its `runId`, `results[].sessionFile`, and for a background call `asyncId`, `asyncDir`, and `<asyncDir>/status.json` keep it current. A finished single run also returns `id`, `name`, `agent`, `task`, `status`, and `sessionFile` at the top of `details`, so a resume that ran in the foreground shows as a child too.
- A call with `tasks` returns the children as `status: "batch"` (foreground) or `status: "started"` (background) with `children: [{ id, name, agent, task, status, sessionFile }]`. Each background child then gets a hidden `subagent_result` message (`display: false`, no turn) with `{ id, status, sessionFile }` when it ends.
- The `subagent-notify` text pairs each run's directory with its session file. A resumed run has a new directory and keeps its earlier session file. The batch shares the first run's `asyncDir` for status updates. A batch of notices goes out as one message per outcome (completed, failed, stopped), since Paseo gives every run of one message the status of its header.
- A foreground call whose runs all moved to the background returns like a background call: `results: []`, `asyncId`, and `asyncDir`.

The [Pi Rust for Paseo](https://github.com/yannelli/pi-rust-paseo) plugin reads each run's `state.json` to show the runs of an agent in its composer pill, and steers, stops, and moves them through the mailbox and the control files below. Its Pi Rust provider runs pi over ACP and shows every run as a child of the tool call that started it, including workflow runs and nested runs, from the same files.

### State and control files

Each run directory has `state.json` (version 1), rewritten when the run changes: the run fields of the bus events (with `toolCallId`, the parent's tool call that started the run, and `workflowName` for a workflow's runs) plus `v`, `runDir`, `asyncDir`, `createdMs`, `finishedMs`, `pid` (the process that writes the file; a gone `pid` with an active status means the writer stopped), `output`, `todo`, and `todoId`. `owner` is the session id (or run id, for a nested run) of the agent that started the run. The extension writes it for runs of its own process, and the runner for detached runs.

Other programs control a run with files:

| File | Effect |
| --- | --- |
| `<agentDir>/ext/subagents/mailbox/<run id>/<name>.json` with `{ from, agent, text, sentAt, kind: "steer" }` | The run reads it as steering after its current tool call |
| `<run dir>/control/stop` | Stops the run |
| `<run dir>/control/background` | Moves a foreground run to the background |

The extension (or the runner) takes each control file within half a second and removes it.

The system prompt section `subagents` lists each enabled agent with the first sentence of its description when the `subagent` tool is active. `action: list` gives the full descriptions, tools, and models. On a pi with context entries, the section lists only the agents that pi does not list (see below).

## Deferred agents

This needs a pi-rust with [yannelli/pi-rust#226](https://github.com/yannelli/pi-rust/pull/226). The extension detects it when `initialize` has `contextEntries` in `features`. Older hosts keep the agent list in the `subagents` section.

On such a host, `resources_discover` returns one context entry per agent: `kind: "agent"`, the name, the description, the usage `Call the subagent tool with agent "<name>".`, and the `exposure` when the file sets it. Entries have no `path`, so the model calls the tool without reading the agent file. Set `contextExposure` in pi's settings, for example `{ "agent": "deferred" }`, to keep the agents out of the system prompt so that `tool_search` finds them. The `exposure` key of an agent file (`direct` or `deferred`) wins over the setting for that agent. Another value gives a warning on stderr and is ignored. With `advertise: false` the extension returns no entries.

The `subagents` section then keeps its usage text and lists only agents that pi does not have as entries: agents without a description, and agents made in `/agents` after the discovery. pi discovers entries only at startup and on `/reload`, and an extension cannot start a discovery. Run `/reload` after you change a description or `exposure`, or delete an agent, so that pi lists the change.

## Compactor active work

The extension publishes its running runs as the `[Active Work]` block `subagents` of the compactor (channel `compactor:active-work`): one line with run id, agent, and the first line of the task per run, at most 10. A finished, failed, or cancelled run leaves the block; no running run removes it. It publishes when a run starts or ends, when it adopts background runs, and again for each `compactor:active-work:sync` request.

## Event bus and RPC

### Events

Besides `subagents:start`, `subagents:stop`, `todo:scope`, `agent:wake`, and `compactor:active-work`, the extension emits versioned events on `pi.events` channel `subagents:event`. Each has `v: 1` and `type`:

| `type` | Data |
| --- | --- |
| `run.queued`, `run.started`, `run.steered`, `run.backgrounded`, `run.finished` | `run`: the run fields of the tool result (`id`, `handle`, `agent`, `task`, `status`, `background`, `owner`, `model`, `turns`, `usage`, `totalUsage`, `contextTokens`, `children`, ...). `run.finished` adds `output` and `structured`. |
| `run.usage` | After each assistant message of a child: `id`, `agent`, `model`, `message` (that message's `input`, `output`, `cacheRead`, `cacheWrite`, `cost`), `total`, and `contextTokens`. |
| `workflow.started`, `workflow.log`, `workflow.finished` | `id`, `name`, and the log line or the result, error, and run ids. |
| `schedule.created`, `schedule.fired`, `schedule.cancelled` | `schedule` (id), `name`, and the started `runs`. |

### RPC

Other extensions send requests on `subagents:rpc`: `{ v: 1, id, method, params, replyTo? }`. The answer goes to `replyTo` (default `subagents:rpc:reply`): `{ v: 1, id, ok: true, result }` or `{ v: 1, id, ok: false, error: { code, message } }`, with `code` `bad_request`, `unsupported_version`, `not_found`, or `failed`. A request with another `v` gets `unsupported_version`.

| Method | Params | Result |
| --- | --- | --- |
| `version` | | `{ version, methods }` |
| `events.channels` | | The channel names |
| `agents.list` | | `{ agents }` with `enabled` |
| `runs.list` | `active?` | `{ runs }` |
| `runs.get` | `id` | The run with `output` and `structured` |
| `runs.output` | `id`, `offset?`, `limit?` | `{ text, details }` |
| `runs.spawn` | The tool's params (`agent`, `task` or `tasks`, options); `async` defaults to `true` | `{ ids, background, runs }`; with `async: false` after the runs end |
| `runs.steer` | `id`, `message`, `from?` | `{ text }` |
| `runs.stop`, `runs.background` | `id` | |
| `runs.resume` | `id`, `task` | Like `runs.spawn` |
| `workflows.list`, `workflows.status` | `id?` | |
| `workflows.run` | `name` or `script`, `input?`, `async?` (default `true`) | `{ id }`, or `{ id, result }` |
| `workflows.stop` | `id` | |
| `schedules.list`, `schedules.create` (the tool's params with `schedule`), `schedules.cancel` (`id`) | | |

RPC runs belong to the session; their notices arrive in its chat like any background run.

## Print mode

In print mode (`pi -p`) pi would end the run while background runs still work. Before pi settles, the extension waits for the session's background runs and their notice, so the agent reads their results and answers. `headlessWaitMinutes` limits the wait (default 0, no limit).

## Config

`<agentDir>/ext/subagents.json`, then `<cwd>/.pi/ext/subagents.json` (project keys win; `piBin` and `extraArgs` apply from the project file only in a trusted project). In a git worktree without this file, the main checkout's copy applies. `/agents settings` edits every key.

| Key | Default | Use |
| --- | --- | --- |
| `asyncByDefault` | `false` | Background runs when the call has no `async` |
| `maxBackground` | `10` | Background runs at once per session; more wait |
| `maxForeground` | `4` | Foreground runs at once; more wait (old name `maxParallel`) |
| `maxTasks` | `8` | Tasks per call |
| `maxRecentRuns` | `20` | Finished runs kept for `/agents runs` and `status` |
| `batchMs` | `1500` | Completion notices that end this close together go out as one message |
| `widget` | `"background"` | Status bar: `background`, `all`, or `off` (`false` too) |
| `fleet` | `true` | The fleet roster below the editor |
| `showCost` | `false` | Cost in the status bar and fleet |
| `showModel` | `false` | Model and thinking level in the status bar and fleet |
| `markdown` | `"assistant"` | Observer Markdown: `off`, `assistant`, or `all` |
| `mentions` | `"model"` | `@` mentions: `model`, `direct`, or `off` |
| `blockMainSpawn` | `false` | The main session's model cannot start runs |
| `toolSpec` | `"compact"` | `compact` or `full` field descriptions in the tool schema |
| `defaultMaxTurns` | `0` | Turn limit for agents without `maxTurns`; 0 is none |
| `graceTurns` | `2` | Turns after the wrap-up warning |
| `maxChildren` | `10` | Subagents one agent may start; 0 is unbounded |
| `maxDepth` | `2` | How deep subagents nest |
| `unknownAgent` | `"fallback"` | `fallback` to `general-purpose`, or `fail` |
| `modelScope` | `[]` | Allowed `provider/id` patterns; empty is no limit |
| `cacheRetention` | `"inherit"` | `inherit`, `short`, or `long` for children |
| `worktrees` | `true` | Allow git worktree runs |
| `scheduling` | `true` | Allow schedules |
| `workflows` | unset | `true` or `false`; unset turns them on unless another `workflow` tool exists |
| `workflowDocs` | `"inline"` | `inline`, `skill`, or `deferred` |
| `transcripts` | `"auto"` | `project` also copies finished sessions into the project |
| `headlessWaitMinutes` | `0` | How long print mode waits for background runs; 0 is no limit |
| `packageAgents` | `true` | Agents from installed packages |
| `packageWorkflows` | `true` | Workflows from installed packages |
| `packageAllow` | `[]` | `package` or `package/name` patterns; empty allows all |
| `disabledAgents` | `[]` | Agents that cannot run |
| `advertise` | `true` | Add the `subagents` system prompt section |
| `messaging` | `true` | The `agent_message` tool and mailbox delivery between agents |
| `piBin` | unset | pi binary for children |
| `extraArgs` | `[]` | Extra child arguments |

Changing `toolSpec`, `scheduling`, `worktrees`, `workflows`, `workflowDocs`, `blockMainSpawn`, or `messaging` in the Settings tab or with `/agents set` registers the tools again and changes the active tools at once; a change made in the file applies at the next session start or `/reload`.

## Crates

The extension uses three dependency-free crates of this repository: `pi-ext-script` (the workflow interpreter, a JSON Schema validator, and a regex engine), `pi-ext-clock` (time zones from TZif and POSIX rules, cron, durations, triggers, and file locks), and `pi-ext-markdown` (Markdown to terminal lines). They replace QuickJS, chrono, and a Markdown crate, which this extension needs only a small part of.

## Not ported from pi-subagents

Missions, the watchdog, supervisor and intercom tools, and in-process child sessions.
