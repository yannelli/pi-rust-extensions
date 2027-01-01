# External extensions

Created 2026-12-30. Last updated 2026-12-30.

An external extension keeps its code in its own repository. This repository pins one commit of it as a git submodule in `external/<name>`. The release workflow builds that commit, signs the result in `index.json`, and publishes the archives with the release. Users install it with `pi install marketplace:<name>`.

## Requirements

- A Rust crate with a binary target that speaks the [native extension protocol](https://github.com/yannelli/pi-rust/blob/main/docs/extensions/native-protocol.md), for example with `pi-ext-sdk`.
- A public `https` repository with a committed `Cargo.lock` and a `LICENSE` or `COPYING` file.
- A binary name of `a-z`, `0-9`, and `-` that no other extension uses and that does not start with `pi-rust-ext`.

The build uses stable Rust. A `rust-toolchain.toml` or `.cargo/config.toml` in the submodule has no effect.

## Add an extension

1. Read the code at the commit you want to pin, with its build scripts and dependencies. The release signs what it builds.
2. Add the submodule and check out the commit:

   ```sh
   git submodule add https://github.com/<owner>/<repo> external/<name>
   git -C external/<name> checkout <tag or commit>
   git config --file .gitmodules submodule.external/<name>.update none
   git add .gitmodules external/<name>
   ```

   Cargo clones the submodules of a git dependency. Without `update = none`, each crate that uses `pi-ext-sdk` from git downloads every external extension.
3. Add the entry to `marketplace.json`:

   ```json
   {
     "name": "<name>",
     "displayName": "<Name>",
     "description": "What it does.",
     "author": { "name": "<Author>", "handle": "<GitHub login>" },
     "website": "https://<website>",
     "external": true,
     "binary": "<binary target>",
     "tags": ["tool"]
   }
   ```

   | Field | Value |
   | --- | --- |
   | `external` | Must be `true` |
   | `binary` | The binary target in the external repository |
   | `author` | The author's `name` and optional GitHub `handle` without `@` |
   | `website` | Optional. An `https` page about the extension. |
   | `portedFrom`, `inspiredBy` | Optional. The [original packages](release.md#marketplace-index) and their authors. |
   | `platforms` | Optional. The release targets to build, by default all five. |
   | `args` | Optional. Default: none. |
   | `version` | Not allowed. The version comes from the pinned `Cargo.toml`. |

   The other fields are the same as for [extensions in this repository](release.md#marketplace-index).
4. Check the pin, build the extension, and start it:

   ```sh
   cargo xtask external > external.json
   bash scripts/check-external.sh external.json
   ```

5. Add the extension to the table in `README.md`, and commit with `feat(<name>): ...`.

## Update an extension

Review the changes between the two commits, then move the submodule:

```sh
git submodule update --init --checkout -- external/<name>
git -C external/<name> fetch --tags
git -C external/<name> checkout <new tag or commit>
git add external/<name>
```

Commit with `feat(<name>): ...` or `fix(<name>): ...`. Other commit types start no release.

## How the release builds them

| Job | Work |
| --- | --- |
| `external` | Runs `cargo xtask external`, which checks each submodule and gives the version, commit, and build matrix |
| `checksums` | Records the SHA-256 of the shared archives in a job output before external code runs |
| `build-external` | Runs `scripts/build-external.sh` for each extension and target. Each archive holds the binary and the repository's `LICENSE*`, `COPYING*`, `NOTICE*`, `README*`, and `THIRD-PARTY-LICENSES*` files |
| `index` | Compares the shared archives with the recorded checksums, takes the expected file from each external artifact (`scripts/collect-external.sh`), and writes `index.json` |

- A failed external build stops the release. CI builds each extension on Linux for every pull request.
- Each entry of the index has `source.repository` and `source.commit`. pi shows them in the extension's details with the author and the website.
- External code does not run in the jobs that sign or publish.
