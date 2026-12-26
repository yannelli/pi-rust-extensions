## Workflow scripts

A workflow is JavaScript run in a sandbox: no files, network, clock, or randomness, only the functions below. It runs as the body of an async function, so `await` works and `return` gives the result. `input` holds the caller's input and `env` holds `{ cwd, workflow }`.

| Function | Does |
| --- | --- |
| `agent(type, task, opts?)` | Runs one subagent and waits. Returns `{ id, handle, agent, status, ok, output, json, error, usage, turns, verified, branch }`. Throws when the run fails, unless `opts.allowFailure` is set. |
| `job(type, task, opts?)` | The same run, not started yet, for `parallel` and `pipeline`. |
| `parallel(items)` | Starts every item at once and returns their results in order. An item is a `job`, a function that returns a `job`, or a plain value. A failed run gives `ok: false` and does not throw. |
| `pipeline(items, stage1, stage2, ...)` | Sends each item through the stages on its own: an item's next stage starts as soon as its own job ends, without waiting for the other items. A stage is `(previous, item, index) => job or value`. Returns the last value of each item. |
| `verify(command, opts?)` | Runs a shell command in the session directory and throws when it fails. Use it as a gate between steps. |
| `sh(command, opts?)` | Runs a shell command and returns `{ command, code, ok, output }` without throwing. |
| `validate(value, schema)` | Checks a value against a JSON Schema and returns the problems (empty when valid). |
| `workflow(name, input?)` | Runs a saved workflow inside this one and returns its result. Workflows nest 3 deep. |
| `log(...values)` | Adds a line to the workflow's progress. `console.log` does the same. |

`opts` of `agent` and `job`: `model` (`provider/id` or a short name), `thinking`, `schema` (JSON Schema; the answer must match and arrives as `json`), `verify` (a command, or `{ command, retries, timeoutSecs }`; the agent fixes failures, up to 2 retries by default), `worktree` (run on a branch of its own), `maxTurns`, `handle`, `cwd` (relative to the session directory), and `allowFailure`. `sh` and `verify` take `cwd` and `timeoutSecs`.

The language is a subset of JavaScript: `let`/`const`, functions and arrows, destructuring, spread, template strings, `if`/`for`/`for...of`/`while`/`switch`, `try`/`catch`/`finally`, `throw new Error(...)`, regex literals, and the usual `Array`, `String`, `Object`, `JSON`, `Math`, and `Number` methods. There is no `Date`, `Math.random`, `eval`, `fetch`, `require`, or `import`.

```js
// Review the changed files in parallel, fix what the reviewers found, and gate on the tests.
const files = input.files ?? [];
const reviews = await parallel(files.map((file) =>
  job("advisor", `Review ${file} for bugs. Answer as JSON.`, {
    schema: { type: "object", required: ["issues"], properties: { issues: { type: "array", items: { type: "string" } } } },
  })));
const issues = reviews.filter((r) => r.ok).flatMap((r) => r.json.issues);
if (issues.length === 0) return { fixed: 0 };
const fix = await agent("build", `Fix these issues:\n- ${issues.join("\n- ")}`, { verify: "cargo test", worktree: true });
await verify("cargo clippy -- -D warnings");
return { fixed: issues.length, branch: fix.branch };
```

```js
// Each module goes through explore, then build, without waiting for the other modules.
return await pipeline(input.modules,
  (_, mod) => job("explore", `List the public API of ${mod}.`),
  (found, mod) => job("build", `Write tests for ${mod}. Its API:\n${found.output}`, { verify: `cargo test -p ${mod}` }));
```
