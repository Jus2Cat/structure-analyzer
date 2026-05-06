# Structure Analyzer

`Structure Analyzer` is a fast Rust-based CLI repo-orientation tool designed to solve the "cold start" problem in unfamiliar codebases, specifically for LLM agents. 

Despite its simplicity, it delivers a massive, almost free boost to agent search speed.

The comparison below measures the time to reach the first task result across five runs: `request only` versus `request + structure analyzer`. 

![Benchmark comparison](assets/benchmark_comparison.png)
*(Model: `gpt5.4-codex-mini`)*

## What The Agent Sees
The tool aggregates directory metadata (file counts, size, extensions) and formats it optimally for context windows, so the agent can make immediate, deterministic decisions.

Output example:

```text
  structure-analyzer/ [dirs 5; files 30; *.md 12, *.ps1 4, *.py 3, *.txt 3, no_ext 2, *.rs 2, *.toml 2, *.exe 1, *.lock 1; 2.1 Mb]
      docs/ [dirs 0; files 10; *.md 10; 47.2 Kb]
          agent-usage.md [4.5 Kb]
          structure_analyzer_compatibility.md [5.0 Kb]
          UX.md [6.6 Kb]
      scripts/ [dirs 0; files 5; *.py 3, *.exe 1, *.ps1 1; 1.9 Mb]
          structure-analyzer.exe [1.9 Mb]
          bench_ue_engine.ps1 [3.4 Kb]
      src/ [dirs 0; files 1; *.rs 1; 42.4 Kb]
          main.rs [42.4 Kb]
      tests/ [dirs 0; files 1; *.rs 1; 22.6 Kb]
          integration_test.rs [22.6 Kb]
```

## Why does it cut navigation time by more than 50%? 

When a session starts, an AI agent is a blind kitten. If you ask it to *"add a fire trail effect to the ball kick"*, it doesn't know your project or repository structure.   

Before starting, the agent needs to find task-relevant files using query-based tools like `ripgrep` or Claude's `Glob` (e.g., searching for `"ball"`). The cost is 5 to 30 requests of blind searching, reading the wrong files, and hallucinating paths. And it still might completely miss `human.cpp` or `punch.rs`, where the actual impact logic lives.  

Paradoxically, **the smarter the model, the longer this takes**, because advanced models over-verify before taking action.

But if you give your agent upfront information about the files and folders in your repository, it acts like a map. It makes the agent significantly faster.

*(Note: It is less useful when names are generic, misleading, or heavily generated. In those cases, it still helps with orientation, but it cannot replace direct file reading).*

## What about context?
You cannot just give the full project structure to your agent if the project has 10,000 files and folders. It will blow up your context window.

To solve this, use `--count-files`:

- **Small repos ( < 300 files ):** It shows the full tree with file leaves and file sizes. A full dump is cheap here.
- **Medium repos ( < 3000 files ):** It shows all directories with aggregated metadata (file counts, sizes, extensions) but hides the file leaves to prevent noise.
- **Large repos: ( > 3000 files ):** It shows a bounded top-level orientation only. 

The agent uses this metadata to narrow the scope progressively:
`orient -> narrow -> count -> narrow again -> inspect exact files`

The core rule is simple: **first reduce the search space, then search content.**

## SessionStart Hook Usage
For the best experience, I evaluate this tool through `hooks.json` on `SessionStart` (routed through the Codex hooks router). By running `--count-files` automatically at the start of a session, the agent receives the appropriate map for the repository size without wasting a single request. 

## Execution Time 
While the primary goal is agent efficiency, the tool is built in Rust to handle massive codebases without stalling the pipeline.

**Dataset:** Local Unreal Engine source tree.
**Size:** 230,126 files, 50,130 directories (without filters).

*Results over 10 runs:*

| Tool | Median | Min | Max | Output Lines |
|---|---|---|---|---|
| `rg --files` + `.ignore_conf` | **1,598.9 ms** | 1,544.9 ms | 2,600.0 ms | 172,798 |
| `structure-analyzer dirs();files()` | 2,144.9 ms | 2,106.3 ms | 2,299.4 ms | 202,345 |
| PowerShell `Get-ChildItem -File` | 17,391.9 ms | 6,807.9 ms | 18,190.5 ms | 230,126 |


## Build & Install

Ask your agent to install this skill + tool via commands:
```powershell
.\build.ps1
.\install.ps1 -RebuildNative
```



*Note: The repository does not commit the Windows binary. The release asset is published separately as `structure-analyzer.exe`.*
