# Structure Analyzer

`Structure Analyzer` is a repo-orientation tool for agents.

Use it when the task depends on finding the right part of a codebase, but the exact file names or paths are still unknown. It reduces broad search, repeated read loops, and wrong first moves by shrinking the search space before content search starts.

If the exact path is already known, skip structure analysis and read the file directly.

## When It Helps

This tool is most useful when directory names and file names still carry semantic signal:

- `Source/ProjectGhost/Character/AI/`
- `services/auth/`
- `docs/`

It is less useful when names are generic, misleading, or heavily generated. In those cases it still helps with orientation, but it cannot replace direct file reading.

## Size-Routed Modes

Start with:

```powershell
structure-analyzer . --count-files
```

Then choose the route by visible file count:

- Small repos, `<=300` files: show the full tree with file leaves and file sizes.
- Medium repos, `301-3000` files: show all directories with metadata such as directory count, file count, size, and extension mix; keep file leaves hidden until the scope is narrow enough.
- Large repos, `>3000` files: show bounded top-level orientation only; then rerun on a narrower root.

In practice the loop is:

```text
orient -> narrow -> count -> narrow again -> inspect exact files
```

The core rule is simple: first reduce the search space, then search content.

## SessionStart Hook Usage

I evaluated the tool through `hooks.json` on `SessionStart`, routed through the Codex hooks router. The startup behavior was split into three repo-size-aware modes:

- Small repos: full path and file map.
- Medium repos: all directories plus per-directory file and extension facts.
- Large repos: partial path map limited by depth, then a second pass on a narrower root.

That routing matters because a full dump is cheap on small repos, noisy on medium repos, and counterproductive on very large repos.

## Benchmark

The comparison below measures the first task result across five runs: `request only` versus `request + structure analyzer`.

![Benchmark comparison](assets/benchmark_comparison.png)

Left: time to reach the first result. Right: number of console commands used to reach it.

## Build

```powershell
.\build.ps1
.\install.ps1 -RebuildNative
cargo test
```

The repository does not commit the Windows binary. The release asset is published separately as `structure-analyzer.exe`.
