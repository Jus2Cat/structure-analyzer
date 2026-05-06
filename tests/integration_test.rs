use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn setup_test_env(name: &str) -> PathBuf {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();

    let dir1 = path.join("dir1");
    fs::create_dir_all(&dir1).unwrap();
    fs::write(dir1.join("file_a.cpp"), vec![0u8; 10]).unwrap();
    fs::write(dir1.join("file_b.h"), vec![0u8; 20]).unwrap();

    let sub_dir1 = dir1.join("sub_dir1");
    fs::create_dir_all(&sub_dir1).unwrap();
    fs::write(sub_dir1.join("file_c.cpp"), vec![0u8; 50]).unwrap();

    let dir2 = path.join("dir2");
    fs::create_dir_all(&dir2).unwrap();
    fs::write(dir2.join("file_d.txt"), vec![0u8; 1536]).unwrap(); // exactly 1.5 Kb
    fs::write(dir2.join("file_e.log"), vec![0u8; 3040870]).unwrap(); // exactly 2.9 Mb

    fs::create_dir_all(path.join("empty_dir")).unwrap();
    fs::write(path.join("no_ext_file"), vec![0u8; 5]).unwrap();

    path
}

fn run_structure_analyzer(args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_structure-analyzer"));
    cmd.arg("--no-default-ignores");
    cmd.arg("--no-gitignore");
    cmd.args(args);
    let output = cmd.output().expect("Failed to execute command");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run_structure_analyzer_with_gitignore(args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_structure-analyzer"));
    cmd.arg("--no-default-ignores");
    cmd.args(args);
    let output = cmd.output().expect("Failed to execute command");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run_structure_analyzer_output(args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_structure-analyzer"));
    cmd.args(args);
    cmd.output().expect("Failed to execute command")
}

fn normalize_time_line(output: &str) -> String {
    output
        .lines()
        .map(|line| {
            if line.starts_with("Time: ") {
                "Time: <elapsed> ms"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn test_01_size_files_only_not_dirs() {
    let path = setup_test_env("test_01");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(); files(size)"]);
    assert!(out.contains("dir1/")); // empty stats produce just the trailing slash
    assert!(out.contains("file_a.cpp [10 B]"));
    assert!(out.contains("file_e.log [2.9 Mb]"));
}

#[test]
fn test_02_size_dirs_only_not_files() {
    let path = setup_test_env("test_02");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(size)"]);
    assert!(out.contains("dir2/ [2.9 Mb]"));
    assert!(!out.contains("file_e.log"));
}
#[test]
fn test_03_only_subdir_count() {
    let path = setup_test_env("test_03");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(dir_count)"]);
    assert!(out.contains("dirs 4")); // root has dir1, dir1/sub_dir1, dir2, empty_dir
    assert!(out.contains("dir1/ [dirs 1]"));
    assert!(!out.contains("[files ")); // ensure file projections are not in the node brackets
}

#[test]
fn test_04_only_file_count() {
    let path = setup_test_env("test_04");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(file_count)"]);
    assert!(out.contains("dir2/ [files 2]"));
    assert!(!out.contains("file_d.txt"));
}

#[test]
fn test_05_dirs_with_specific_files_hidden_files() {
    let path = setup_test_env("test_05");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(file_count, ext=cpp)"]);
    assert!(out.contains("dir1/ [files 2]")); // sub_dir1's cpp file is counted + dir1's cpp file = 2
    assert!(!out.contains("dir2/")); // dir2 has no cpp files, so it is pruned!
    assert!(!out.contains("file_a.cpp"));
}

#[test]
fn test_06_dirs_with_specific_files_shown_files() {
    let path = setup_test_env("test_06");
    let out = run_structure_analyzer(&[
        path.to_str().unwrap(),
        "-q",
        "dirs(file_count, ext=cpp); files(size)",
    ]);
    assert!(out.contains("dir1/ [files 1]"));
    assert!(out.contains("file_a.cpp [10 B]"));
    assert!(out.contains("file_c.cpp [50 B]"));
    assert!(!out.contains("file_b.h")); // filtered out
}

#[test]
fn test_07_size_range_filtered() {
    let path = setup_test_env("test_07");
    let out = run_structure_analyzer(&[
        path.to_str().unwrap(),
        "-q",
        "dirs(file_count, size=1kb..5mb); files(size)",
    ]);
    assert!(out.contains("dir2/ [files 2]"));
    assert!(out.contains("file_d.txt [1.5 Kb]"));
    assert!(out.contains("file_e.log [2.9 Mb]"));
    assert!(!out.contains("file_a.cpp")); // too small
}

#[test]
fn test_08_or_logic_multiple_paths() {
    let path = setup_test_env("test_08");
    let path_str = path.to_str().unwrap();
    let out = run_structure_analyzer(&[
        path_str,
        "-q",
        "files(ext=cpp)",
        path_str,
        "-q",
        "files(ext=log)",
    ]);

    assert!(out.contains("file_a.cpp"));
    assert!(out.contains("file_e.log"));
    assert!(!out.contains("file_b.h"));
}

#[test]
fn test_09_depth_limit() {
    let path = setup_test_env("test_09");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(dir_count, depth=1)"]);

    assert!(out.contains("dir1/"));
    assert!(!out.contains("sub_dir1/")); // Exceeds depth 1
}

#[test]
fn test_10_extension_format_including_no_ext() {
    let path = setup_test_env("test_10");
    let out = run_structure_analyzer(&[path.to_str().unwrap(), "-q", "dirs(exts)"]);

    assert!(out.contains("*.cpp 2"));
    assert!(out.contains("no_ext 1"));
    assert!(out.contains("*.txt 1"));
}

#[test]
fn test_11_threshold_size() {
    let path = setup_test_env("test_11");
    let out = run_structure_analyzer(&[
        path.to_str().unwrap(),
        "-q",
        "dirs(file_count, size=>2mb); files(size)",
    ]);

    assert!(out.contains("file_e.log [2.9 Mb]"));
    assert!(!out.contains("file_d.txt"));
}

#[test]
fn test_12_count_files_outputs_number_only_and_respects_ignore_conf() {
    let path = setup_test_env("test_12");
    fs::create_dir_all(path.join("dist")).unwrap();
    fs::write(path.join("dist").join("hidden.txt"), "hidden").unwrap();
    fs::write(path.join("hidden.log"), "hidden").unwrap();
    fs::write(path.join("keep.log"), "visible").unwrap();
    fs::write(path.join(".ignore_conf"), "dist\n*.log\n!keep.log\n").unwrap();

    let output = run_structure_analyzer_output(&[path.to_str().unwrap(), "--count-files"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success());
    assert_eq!(stdout.trim(), "7");
    assert_eq!(stderr, "");
}

#[test]
fn test_13_missing_directory_reports_fuzzy_suggestion_and_retry_hint() {
    let mut root = std::env::current_dir().unwrap();
    root.push("test_data");
    root.push("test_13");
    let _ = fs::remove_dir_all(&root);
    let source_dir = root.join("Source");
    fs::create_dir_all(&source_dir).unwrap();

    let missing_path = root.join("Sorce");
    let output = run_structure_analyzer_output(&[missing_path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains(&format!(
        "Error: Directory not found: {}",
        missing_path.display()
    )));
    assert!(stderr.contains(&format!("Suggested path: {}", source_dir.display())));
    assert!(stderr.contains(&format!(
        "Hint: Retry with: structure-analyzer {}",
        source_dir.display()
    )));
}

#[test]
fn test_14_file_path_reports_file_reader_hint() {
    let path = setup_test_env("test_14");
    let file_path = path.join("single.rs");
    fs::write(&file_path, "fn main() {}\n").unwrap();

    let output = run_structure_analyzer_output(&[file_path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains(&format!(
        "Error: Expected directory, got file: {}",
        file_path.display()
    )));
    assert!(stderr.contains("Hint: Read the file directly instead of running a structure pass."));
    assert!(stderr.contains(&format!(
        "Hint: Path to read directly: {}",
        file_path.display()
    )));
}

#[test]
fn test_15_cli_ignore_hides_matching_names_at_any_depth() {
    let path = setup_test_env("test_15");

    let output = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--count-files",
        "--ignore",
        "*.log",
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert_eq!(stdout.trim(), "5");
}

#[test]
fn test_16_invalid_cli_ignore_reports_actionable_hint() {
    let path = setup_test_env("test_16");

    let output = run_structure_analyzer_output(&[path.to_str().unwrap(), "--ignore", "["]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains("Error: Invalid ignore pattern:"));
    assert!(stderr.contains(
        "Hint: Retry with a valid glob, for example: structure-analyzer . --ignore dist"
    ));
}

#[test]
fn test_17_no_gitignore_and_no_default_ignores_disable_separate_sources() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_17");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join(".gitignore"), "*.tmp\n").unwrap();
    fs::write(path.join(".ignore_conf"), "*.secret\n").unwrap();
    fs::write(path.join("keep.txt"), "keep").unwrap();
    fs::write(path.join("visible.tmp"), "tmp").unwrap();
    fs::write(path.join("visible.secret"), "secret").unwrap();

    let default_output = run_structure_analyzer_output(&[path.to_str().unwrap(), "--count-files"]);
    let no_gitignore_output =
        run_structure_analyzer_output(&[path.to_str().unwrap(), "--count-files", "--no-gitignore"]);
    let no_default_output = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--count-files",
        "--no-default-ignores",
    ]);

    assert_eq!(String::from_utf8_lossy(&default_output.stdout).trim(), "3");
    assert_eq!(
        String::from_utf8_lossy(&no_gitignore_output.stdout).trim(),
        "4"
    );
    assert_eq!(
        String::from_utf8_lossy(&no_default_output.stdout).trim(),
        "4"
    );
}

#[test]
fn test_18_sort_name_orders_directories_and_files_alphabetically() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_18");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join("zeta_dir")).unwrap();
    fs::create_dir_all(path.join("alpha_dir")).unwrap();
    fs::write(path.join("zeta.txt"), "zeta").unwrap();
    fs::write(path.join("alpha.txt"), "alpha").unwrap();

    let output = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--sort",
        "name",
        "-q",
        "dirs(); files()",
    ]);
    let out = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert_eq!(out.matches("Structure Analyzer for:").count(), 1);
    assert!(out.find("alpha_dir/").unwrap() < out.find("zeta_dir/").unwrap());
    assert!(out.find("alpha.txt").unwrap() < out.find("zeta.txt").unwrap());
}

#[test]
fn test_19_missing_directory_without_close_match_uses_nearest_existing_directory_hint() {
    let mut root = std::env::current_dir().unwrap();
    root.push("test_data");
    root.push("test_19");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let missing_path = root.join("missing");
    let output = run_structure_analyzer_output(&[missing_path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout, "");
    assert!(stderr.contains(&format!(
        "Error: Directory not found: {}",
        missing_path.display()
    )));
    assert!(stderr.contains(&format!(
        "Hint: Retry on the nearest existing directory: structure-analyzer {}",
        root.display()
    )));
}

#[test]
fn test_20_missing_directory_suggests_similar_file_and_routes_to_file_reader() {
    let mut root = std::env::current_dir().unwrap();
    root.push("test_data");
    root.push("test_20");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let expected_file = root.join("alpha.txt");
    fs::write(&expected_file, "alpha").unwrap();

    let missing_path = root.join("alpah.txt");
    let output = run_structure_analyzer_output(&[missing_path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains(&format!("Suggested path: {}", expected_file.display())));
    assert!(stderr.contains(&format!(
        "Hint: Suggested path is a file. Switch to direct file reading: {}",
        expected_file.display()
    )));
}

#[test]
fn test_21_root_gitignore_hides_matching_files_unless_disabled() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_21");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join(".gitignore"), "*.tmp\n").unwrap();
    fs::write(path.join("keep.txt"), "keep").unwrap();
    fs::write(path.join("hide.tmp"), "hide").unwrap();

    let default_output =
        run_structure_analyzer_with_gitignore(&[path.to_str().unwrap(), "-q", "dirs(); files()"]);
    let no_gitignore_output = run_structure_analyzer_with_gitignore(&[
        path.to_str().unwrap(),
        "--no-gitignore",
        "-q",
        "dirs(); files()",
    ]);

    assert!(default_output.contains("keep.txt"));
    assert!(!default_output.contains("hide.tmp"));
    assert!(no_gitignore_output.contains("hide.tmp"));
}

#[test]
fn test_22_nested_gitignore_and_ignore_apply_below_root() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_22");
    let _ = fs::remove_dir_all(&path);
    let gitignore_dir = path.join("gitignore_nested");
    let ignore_dir = path.join("ignore_nested");
    fs::create_dir_all(&gitignore_dir).unwrap();
    fs::create_dir_all(&ignore_dir).unwrap();
    fs::write(gitignore_dir.join(".gitignore"), "*.secret\n").unwrap();
    fs::write(ignore_dir.join(".ignore"), "*.cache\n").unwrap();
    fs::write(gitignore_dir.join("keep.txt"), "keep").unwrap();
    fs::write(gitignore_dir.join("hide.secret"), "hide").unwrap();
    fs::write(ignore_dir.join("keep.txt"), "keep").unwrap();
    fs::write(ignore_dir.join("hide.cache"), "hide").unwrap();

    let default_output =
        run_structure_analyzer_with_gitignore(&[path.to_str().unwrap(), "-q", "dirs(); files()"]);
    let no_gitignore_output = run_structure_analyzer_with_gitignore(&[
        path.to_str().unwrap(),
        "--no-gitignore",
        "-q",
        "dirs(); files()",
    ]);

    assert!(default_output.contains("keep.txt"));
    assert!(!default_output.contains("hide.secret"));
    assert!(!default_output.contains("hide.cache"));
    assert!(no_gitignore_output.contains("hide.secret"));
    assert!(no_gitignore_output.contains("hide.cache"));
}

#[test]
fn test_23_cli_ignore_still_applies_without_default_ignores_or_gitignore() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_23");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join(".ignore_conf"), "*.log\n").unwrap();
    fs::write(path.join(".gitignore"), "*.tmp\n").unwrap();
    fs::write(path.join("keep.txt"), "keep").unwrap();
    fs::write(path.join("hide.txt"), "hide by cli").unwrap();
    fs::write(
        path.join("show.log"),
        "shown because default ignores are off",
    )
    .unwrap();
    fs::write(path.join("show.tmp"), "shown because gitignore is off").unwrap();

    let output = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--count-files",
        "--no-default-ignores",
        "--no-gitignore",
        "--ignore",
        "hide.txt",
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success());
    assert_eq!(stdout.trim(), "5");
    assert_eq!(stderr, "");
}

#[test]
fn test_24_count_files_outputs_number_only_and_respects_cli_ignore() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_24");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join("nested")).unwrap();
    fs::create_dir_all(path.join("dist")).unwrap();
    fs::write(path.join("visible.txt"), "visible").unwrap();
    fs::write(path.join("nested").join("child.txt"), "child").unwrap();
    fs::write(path.join("dist").join("skip.txt"), "ignored by cli").unwrap();

    let output = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--count-files",
        "--ignore",
        "dist",
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success());
    assert_eq!(stdout.trim(), "2");
    assert_eq!(stderr, "");
}

#[test]
fn test_25_small_tree_output_matches_normalized_contract() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_25");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join("alpha")).unwrap();
    fs::write(path.join("beta.txt"), "beta").unwrap();

    let output = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--sort",
        "name",
        "-q",
        "dirs(); files()",
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let normalized = normalize_time_line(&stdout);
    let canonical_path = path.canonicalize().unwrap();
    let expected = format!(
        "Structure Analyzer for: {}\nQuery: dirs(); files()\n--------------------------------------------------\ntest_25/\n    alpha/\n    beta.txt\n--------------------------------------------------\nTotal scanned: 1 files, 1 directories.\nTime: <elapsed> ms\n",
        canonical_path.display()
    );

    assert!(output.status.success());
    assert_eq!(normalized, expected);
}

#[test]
fn test_26_help_uses_clear_examples_for_agent_workflows() {
    let output = run_structure_analyzer_output(&["--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("Examples:"));
    assert!(stdout.contains("1. Summarize a repo before choosing files to read:"));
    assert!(stdout.contains("structure-analyzer . --ignore dist --ignore coverage"));
    assert!(!stdout.contains("--max-files"));
    assert!(stdout.contains("2. Show root-level facts without expanding every subtree:"));
    assert!(stdout
        .contains("structure-analyzer . -q \"dirs(dir_count=0, file_count=0, size=0, exts=0)\""));
    assert!(stdout.contains("3. Analyze the same directory twice with different filters:"));
    assert!(stdout.contains("structure-analyzer src -q \"dirs(file_count, ext=rs); files(size, ext=rs)\" src -q \"dirs(file_count, ext=toml); files(size, ext=toml)\""));
}

#[test]
fn test_27_repo_distribution_files_expose_structure_analyzer_command() {
    let root = std::env::current_dir().unwrap();
    let required_files = [
        "SKILL.md",
        "README.md",
        "build.ps1",
        "install.ps1",
        "uninstall.ps1",
        "pyproject.toml",
        "scripts/structure_analyzer.py",
        "assets/benchmark_comparison.png",
    ];

    for relative in required_files {
        assert!(root.join(relative).exists(), "missing {relative}");
    }

    let skill_text = fs::read_to_string(root.join("SKILL.md")).unwrap();
    let pyproject_text = fs::read_to_string(root.join("pyproject.toml")).unwrap();
    let install_text = fs::read_to_string(root.join("install.ps1")).unwrap();

    assert!(skill_text.contains("structure-analyzer ."));
    assert!(skill_text.contains("If exact file paths are already known, skip this and read those files directly."));
    assert!(skill_text.contains("Files counted but not shown individually:"));
    assert!(pyproject_text.contains("structure-analyzer = \"structure_analyzer:main\""));
    assert!(
        install_text.contains("Install-PythonCommandLaunchers -CommandName \"structure-analyzer\"")
    );
}

#[test]
fn test_28_skill_root_ignore_conf_applies_to_query_mode() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_31");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join("target")).unwrap();
    fs::write(path.join("keep.txt"), "keep").unwrap();
    fs::write(path.join("target").join("hidden.txt"), "hidden").unwrap();

    let default_count =
        run_structure_analyzer_output(&[path.to_str().unwrap(), "--count-files", "--no-gitignore"]);
    let no_default_count = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--count-files",
        "--no-default-ignores",
        "--no-gitignore",
    ]);

    assert!(default_count.status.success());
    assert_eq!(String::from_utf8_lossy(&default_count.stdout).trim(), "1");
    assert!(no_default_count.status.success());
    assert_eq!(
        String::from_utf8_lossy(&no_default_count.stdout).trim(),
        "2"
    );
}

#[test]
fn test_29_skill_root_ignore_conf_matches_legacy_noise_defaults() {
    let mut path = std::env::current_dir().unwrap();
    path.push("test_data");
    path.push("test_29");
    let _ = fs::remove_dir_all(&path);

    for directory in [
        ".git",
        "Binaries",
        "Intermediate",
        "Saved",
        "DerivedDataCache",
        "Build",
        "build",
    ] {
        fs::create_dir_all(path.join(directory)).unwrap();
        fs::write(path.join(directory).join("hidden.txt"), "hidden").unwrap();
    }
    fs::write(path.join("keep.txt"), "keep").unwrap();

    let default_count =
        run_structure_analyzer_output(&[path.to_str().unwrap(), "--count-files", "--no-gitignore"]);
    let no_default_count = run_structure_analyzer_output(&[
        path.to_str().unwrap(),
        "--count-files",
        "--no-default-ignores",
        "--no-gitignore",
    ]);

    assert!(default_count.status.success());
    assert_eq!(String::from_utf8_lossy(&default_count.stdout).trim(), "1");
    assert!(no_default_count.status.success());
    assert_eq!(
        String::from_utf8_lossy(&no_default_count.stdout).trim(),
        "7"
    );
}

#[test]
fn test_30_replace_defaults_is_not_a_hidden_alias() {
    let path = setup_test_env("test_30");
    let output = run_structure_analyzer_output(&[path.to_str().unwrap(), "--replace-defaults"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(stderr.contains("Error: Unknown option: --replace-defaults"));
}
