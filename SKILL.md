---
name: structure-analyzer
description: Use when exact target files are unknown in an unfamiliar workspace, especially before broad recursive exploration or deciding which directories/roots deserve inspection.
---

# Structure Analyzer

## Core Rule

When exact target files are unknown, classify the visible file count first, then map with the right amount of detail.

If exact file paths are already known, skip this and read those files directly.

```powershell
structure-analyzer . --count-files
```

This prevents two failures: dumping too much tree on large workspaces, or hiding useful file leaves on small ones.

## Size Route

Use the count from `--count-files`:

- `<=300` files (small project): show every directory and file leaf with sizes.
- `301-3000` files (medium project): show every directory with metadata; keep file leaves hidden only until the scope is narrow enough for file-level candidates.
- `>3000` files (big project): show top structure with counts/types, then narrow the scope and rerun.

Commands:

```powershell
# <=300: full map with file sizes
structure-analyzer . -q "dirs(dir_count,file_count,size,exts); files(size)"

# 301-3000: all directories, rich metadata, no file leaves
structure-analyzer . -q "dirs(dir_count,file_count,size,exts=2)"

# >3000: bounded orientation with extension mix; do not stop here
structure-analyzer . -q "dirs(dir_count=2,file_count=2,exts=2,depth=3)"
```

## How To Narrow

On the medium and large routes, use this loop:

- `orient -> narrow -> count -> narrow -> file-level view`

Narrow from the strongest visible signal for the task:

- names matching the task 
- high file counts or large size that explain where complexity lives
- generated/cache-looking roots that should be ignored for this run

If file names are hidden, rerun with a narrower scope or filter:

```powershell
structure-analyzer .\Source -q "dirs(dir_count,file_count,size,exts=2)"
structure-analyzer .\Source -q "dirs(file_count=2,exts=2,prune,ext=cpp|h,depth=4)"
structure-analyzer . --ignore Generated --ignore ThirdParty
```

Guidance:

- file names hidden on this route means the current scope is still too broad for file-level inspection
- narrow by the strongest visible signal for your task until file names appear
- if file names are still hidden, re-check the narrower scope with `--count-files` and keep narrowing until a file-level view becomes possible
- allowed: narrow visible candidate directories by path until file-level candidates appear, then inspect those files directly
- do not use content search to narrow those directories before file-level candidates are known
- move from structure mapping to direct file reading once exact files are known

Narrowing cycle commands:

```powershell
structure-analyzer <narrower-scope> --count-files

# if <=300
structure-analyzer <narrower-scope> -q "dirs(dir_count,file_count,size,exts); files(size)"

# if 301-3000
structure-analyzer <narrower-scope> -q "dirs(dir_count,file_count,size,exts=2)"

# if >3000
structure-analyzer <narrower-scope> -q "dirs(dir_count=2,file_count=2,exts=2,depth=3)"
```

## Read Markers

When file sizes are visible:

- file size is a reading-cost marker, not a rule
- `<12 KB`: usually safe to read fully if relevant
- `12-40 KB`: read fully only when the file is central
- `>40 KB`: large files are expensive to read fully. Read them fully only when they look like likely owners of the behavior; otherwise reduce uncertainty first.

## Output Signals

- `Files counted but not shown individually:` is expected outside the `<=300` route.
- `Directories counted but not shown because of depth:` means the visible roots are only a frontier, not a conclusion; this output is incomplete until the scope is narrow enough for a file-level view.
- `Total scanned:` is after `.gitignore`, `.ignore`, `.ignore_conf`, and `--ignore`.

## Avoid

- Do not start with `--help`; 
- Do not replace this with broad recursive inspection when path is unknown.
- Do not stop use `structure-analyzer` after a `>300` root map (> small); it is only orientation.
- Do not disable default ignores unless generated/cache output is the target.

## Need

- Start with `structure-analyzer <analyze_project_directory> --count-files` (`structure-analyzer <path> --count-files` first -> then `structure-analyzer <path1> <params1> <path2> <params2>...` -> then `structure-analyzer <path> <params>...` again (if needed)...)
- Try to research directory details based on current task with `structure-analyzer`
- For medium or big projects you need to use `structure-analyzer` 2 times minimum.
- Edit wrong default ignores if It's reason of misunderstanding