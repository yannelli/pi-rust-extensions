# Benchmarks

Created 2026-12-24. Last updated 2026-12-31.

## Agent sessions

[pi-agent-bench](https://github.com/yannelli/pi-agent-bench) is the standard benchmark for these extensions. It runs real Pi RPC sessions against a loopback provider that replays fixed OpenAI and Anthropic streams. It compares builds with no extensions, the top 5, 10, or 15 extensions, and the full catalog. Its methodology and research are in that repository.

Compare a change with its base on Linux:

```bash
git clone https://github.com/yannelli/pi-agent-bench ../pi-agent-bench
cd ../pi-agent-bench
git checkout --detach ed82b54f0c305f560dfc7b1f890e924520d59069
git apply ../pi-rust-extensions/scripts/bench-tiers.patch
python3 -m pi_agent_bench fetch-pi target/pi
# Build both revisions with `cargo build --release --locked -p pi-rust-ext --bins`, then:
python3 -m pi_agent_bench stage ../pi-rust-extensions-base builds/base
python3 -m pi_agent_bench stage ../pi-rust-extensions builds/change
mkdir -p results
python3 -m pi_agent_bench run --pi target/pi/pi builds/base builds/change > results/run.jsonl
python3 -m pi_agent_bench report results/run.jsonl --baseline base --fail-on-regression
```

The patch adds RTK, ZenTUI, and turn-stats to the pinned benchmark's `all` and `solo` tiers and leaves out [external extensions](external.md). The smaller tiers and catalog checks stay the same. Compare builds with the same catalog.

Use `--tiers solo` to measure each extension alone. A change that slows any tier needs a fix before it ships.

The CI job `real-pi` on Ubuntu runs one round of every tier and both suites with a debug build of this branch and the current pi release. It fails only when a scripted turn does not complete. Shared runners are too noisy to gate on timing.

### What extensions cost pi

pi sends each subscribed event to the extension with its payload and a context snapshot, and waits for the reply. An extension that subscribes to an event it rarely uses pays that cost on every turn. Subscribe with `Extension::on_later` and `Host::subscribe_events` when a config or mode decides whether the extension needs the event, as `hooks`, `statusline` and `iterm2` do.

`provider_stream_event` sends each new chunk. `message_update` resends the entire response so far. With 8,000 chunks delivered at once, pi 0.13.35 took 0.2 s without a stream subscription, 3.8 s with `provider_stream_event`, and 31 s with `message_update` (`x86_64` Linux, 2026-12-27).

Background work that reads the whole session branch, as `observational-memory` does, competes with the turn for pi's time.

## Native calls

`scripts/bench-runtime.py` measures direct extension calls without the agent loop: `todo` list calls, `tool-results` cleanup of 1,000 terminal lines, and startup with 1 and 21 extensions. Run `python3 scripts/bench-runtime.py --help` for the build commands.

## Daemon

`scripts/bench-daemon.py` compares builds of pi and of the [`daemon`](../extensions/daemon/README.md) extension in paired rounds: start times and memory of pi with and without the extension, and the daemon's memory, idle CPU, attach time, key echo, and relay speed. It takes about a minute.

```bash
python3 scripts/bench-daemon.py before=PI,PI_RUST_EXT after=PI,PI_RUST_EXT
```
