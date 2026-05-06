import os
import subprocess
import sys


def _candidate_executable_paths(script_dir):
    binary_name = "structure-analyzer.exe" if os.name == "nt" else "structure-analyzer"
    repo_root = os.path.abspath(os.path.join(script_dir, ".."))

    candidates = [
        os.path.join(script_dir, binary_name),
        os.path.join(repo_root, "target", "release", binary_name),
        os.path.join(repo_root, "target", "debug", binary_name),
    ]

    unique_candidates = []
    for candidate in candidates:
        if candidate not in unique_candidates:
            unique_candidates.append(candidate)
    return unique_candidates


def _resolve_executable(script_dir):
    for candidate in _candidate_executable_paths(script_dir):
        if os.path.exists(candidate):
            return candidate
    return None


def main(argv=None):
    if argv is None:
        argv = sys.argv[1:]

    script_dir = os.path.dirname(os.path.abspath(__file__))
    exe_path = _resolve_executable(script_dir)

    if exe_path is None:
        print("structure-analyzer executable not found.", file=sys.stderr)
        print("Run .\\build.ps1 or .\\install.ps1 -RebuildNative from the skill directory.", file=sys.stderr)
        return 1

    try:
        return subprocess.call([exe_path, *argv])
    except OSError as exc:
        print(f"Error running structure-analyzer executable: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
