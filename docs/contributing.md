# Contributing

Bug reports and ideas are welcome in the
[issue tracker](https://github.com/Jair-dev57/ozaru/issues).

## Set up the project

You need [Rust](https://rustup.rs/) and [uv](https://docs.astral.sh/uv/).

```bash
git clone https://github.com/Jair-dev57/ozaru.git
cd ozaru
uv run pytest
```

## Test and measure the engine

OZARU ENGINE, the Rust crate in `crates/engine`, has its own tests and
benchmarks:

```bash
cargo test -p ozaru-engine
cargo bench -p ozaru-engine
```

Run the same line coverage check as GitHub Actions from the repository root:

```bash
bash crates/engine/coverage.sh
```

The script installs a separate Rust toolchain with matching LLVM tools and keeps
cargo-llvm-cov under `target/coverage-tools`. It leaves the default compiler and
global Cargo binaries alone. The full engine suite must pass with at least 90%
line coverage. When upgrading the pins, compare the line counts on the same
commit before and after the upgrade. Keep the normal test matrix on stable Rust.

## Preview the documentation

```bash
uv run --group docs mkdocs serve
```

Then open <http://127.0.0.1:8000>. The page reloads when you save a file.

## How the examples are tested

The code in this documentation is not pasted into the pages. Each example lives
in `docs_src/` as a real `.py` file, next to a `.out` file with its exact output,
and the pages include both.

`tests/test_docs_src.py` runs every example against the sample report and fails
if its output changes. To add an example, create both files and include them with:

````markdown
```python
;--8<-- "docs_src/my_example.py"
```
````

## Every change updates the docs

If a change affects users, the same commit also updates:

- the affected pages in `docs/`
- [Limitations](reference/limitations.md), if it removes or adds one
- the **Unreleased** section of the [Changelog](changelog.md)

## Branches

Work is done on branches, named by what they are for:

| Branch | Use |
|---|---|
| `main` | Only published versions: every tag `vX.Y.Z` is on `main`. |
| `develop` | Where finished work is integrated; the next version is built here. |
| `feature/<name>` | New functionality, from `develop`, such as `feature/compare-pdfs`. |
| `bugfix/<name>` | A bug found in what is not published yet, from `develop`. |
| `chore/<name>` | Maintenance: dependencies, CI, configuration, from `develop`. |
| `docs/<name>` | Changes to the documentation only, from `develop`. |
| `release/X.Y.Z` | Preparing a version, from `develop`. |
| `hotfix/<name>` | An urgent fix of what is published, from `main`. |

A branch is merged with `git merge --no-ff` once its CI passes and the tests pass, and then it is deleted, here and
on GitHub: the merge commit keeps the record of what it did, and every version keeps its tag. So only `main`,
`develop` and the work in progress are listed.

## Every change updates the docs

If a change affects users, the same commit also updates:

- the affected pages in `docs/`
- [Limitations](reference/limitations.md), if it removes or adds one
- the **Unreleased** section of the [Changelog](changelog.md)

## Release a new version

Pushing to `main` doesn't publish anything. Releases group several changes:

1. Wait for the CI of `develop` to pass, then create `release/X.Y.Z` from it.
2. Set the new version in `Cargo.toml` and move the **Unreleased** changelog entries under it, and push it (if
   only the version changed, there is nothing new for CI to check).
3. Merge the branch into `main` with `--no-ff` and push `main`.
4. Create and push the tag, for example `git tag v0.1.1 && git push origin v0.1.1`. Its CI builds the wheels for
   every platform, tests each on its platform, and publishes them only if all pass.
5. Merge `main` back into `develop`, and delete the release branch.

The tag starts the workflow that publishes to PyPI. Don't push other branches while it runs: more runs crowd the
macOS runners. If GitHub cancels a job waiting for a runner, the `Retry cancelled jobs` workflow runs it again (up
to twice), when the run ends and every 15 minutes (GitHub doesn't tell it when a tag's run ends); a job that
fails on its own is never retried.

A fix of something already published is a `hotfix/<name>` branch from `main`: merge it into `main`, tag the new
version as above, and merge `main` into `develop` too.
