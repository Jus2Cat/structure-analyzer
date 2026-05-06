use globset::{GlobBuilder, GlobMatcher};
use ignore::{WalkBuilder, WalkState};
use rustc_hash::{FxHashMap, FxHashSet};
use std::borrow::Cow;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process;
use std::sync::{mpsc, Arc};
use std::time::Instant;
use strsim::jaro_winkler;

const DEFAULT_QUERY: &str = "dirs(dir_count, file_count, size, exts=0)";
const COUNT_FILES_QUERY: &str = "dirs(file_count=0)";
const TOOL_COMMAND: &str = "structure-analyzer";
const DEFAULT_IGNORE_CONF_FILE: &str = ".ignore_conf";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SortMode {
    Mtime,
    Name,
}

impl SortMode {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "mtime" => Some(Self::Mtime),
            "name" => Some(Self::Name),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Size parsing
// ---------------------------------------------------------------------------

fn parse_size(size_string: &str) -> Option<u64> {
    let size_string = size_string.trim().to_lowercase();
    let split_index = size_string
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(size_string.len());
    let numeric_part: f64 = size_string[..split_index].parse().ok()?;
    let multiplier = match size_string[split_index..].trim() {
        "b" | "" => 1.0,
        "kb" | "k" => 1024.0,
        "mb" | "m" => 1024.0 * 1024.0,
        "gb" | "g" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    Some((numeric_part * multiplier) as u64)
}

fn parse_size_filter(filter_string: &str) -> (Option<u64>, Option<u64>) {
    if let Some(rest) = filter_string.strip_prefix('>') {
        return (parse_size(rest), None);
    }
    if let Some(rest) = filter_string.strip_prefix('<') {
        return (None, parse_size(rest));
    }
    if let Some(idx) = filter_string.find("..") {
        return (
            parse_size(&filter_string[..idx]),
            parse_size(&filter_string[idx + 2..]),
        );
    }
    (None, None)
}

// ---------------------------------------------------------------------------
// Query
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Query {
    // 8-byte aligned first for optimal struct padding
    filter_size_min: u64,
    filter_size_max: u64,
    filter_exts: Option<FxHashSet<String>>,
    filter_depth: Option<usize>,

    dir_count_max_depth: Option<usize>,
    file_count_max_depth: Option<usize>,
    dir_size_max_depth: Option<usize>,
    dir_exts_max_depth: Option<usize>,

    // output flags
    dir_count: bool,
    file_count: bool,
    dir_size: bool,
    dir_exts: bool,
    show_files: bool,
    file_size: bool,
    file_ext: bool,
    prune_empty: bool,
    // pre-computed hot-path flags
    needs_size: bool,
    needs_ext_tracking: bool,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            filter_size_min: 0,
            filter_size_max: u64::MAX,
            filter_exts: None,
            filter_depth: None,
            dir_count_max_depth: None,
            file_count_max_depth: None,
            dir_size_max_depth: None,
            dir_exts_max_depth: None,
            dir_count: false,
            file_count: false,
            dir_size: false,
            dir_exts: false,
            show_files: false,
            file_size: false,
            file_ext: false,
            prune_empty: false,
            needs_size: false,
            needs_ext_tracking: false,
        }
    }
}

impl Query {
    fn apply_filter(&mut self, filter_item: &str) {
        if let Some(rest) = filter_item.strip_prefix("ext=") {
            self.filter_exts = Some(
                rest.split('|')
                    .map(|ext_string| ext_string.trim().trim_start_matches('.').to_lowercase())
                    .collect(),
            );
        } else if let Some(rest) = filter_item.strip_prefix("size=") {
            let (min_size, max_size) = parse_size_filter(rest);
            if let Some(min_val) = min_size {
                self.filter_size_min = min_val;
            }
            if let Some(max_val) = max_size {
                self.filter_size_max = max_val;
            }
        } else if let Some(rest) = filter_item.strip_prefix("depth=") {
            self.filter_depth = rest.parse().ok();
        }
    }

    fn parse(query_string: &str) -> Self {
        let mut query = Self::default();

        for part in query_string.split(';').map(str::trim) {
            if let Some(inner) = part.strip_prefix("dirs(").and_then(|s| s.strip_suffix(')')) {
                for item in inner.split(',').map(str::trim) {
                    match item {
                        "dir_count" | "count" => query.dir_count = true,
                        s if s.starts_with("dir_count=") => {
                            query.dir_count = true;
                            if let Ok(d) = s[10..].parse::<usize>() {
                                query.dir_count_max_depth = Some(d);
                            }
                        }
                        s if s.starts_with("count=") => {
                            query.dir_count = true;
                            if let Ok(d) = s[6..].parse::<usize>() {
                                query.dir_count_max_depth = Some(d);
                            }
                        }
                        "file_count" | "files" => query.file_count = true,
                        s if s.starts_with("file_count=") => {
                            query.file_count = true;
                            if let Ok(d) = s[11..].parse::<usize>() {
                                query.file_count_max_depth = Some(d);
                            }
                        }
                        s if s.starts_with("files=") => {
                            query.file_count = true;
                            if let Ok(d) = s[6..].parse::<usize>() {
                                query.file_count_max_depth = Some(d);
                            }
                        }
                        "size" => query.dir_size = true,
                        s if s.starts_with("size=")
                            && s[5..].chars().all(|c| c.is_ascii_digit()) =>
                        {
                            query.dir_size = true;
                            if let Ok(d) = s[5..].parse::<usize>() {
                                query.dir_size_max_depth = Some(d);
                            }
                        }
                        "exts" => query.dir_exts = true,
                        s if s.starts_with("exts=") => {
                            query.dir_exts = true;
                            if let Ok(d) = s[5..].parse::<usize>() {
                                query.dir_exts_max_depth = Some(d);
                            }
                        }
                        "prune" => query.prune_empty = true,
                        _ => query.apply_filter(item),
                    }
                }
            } else if let Some(inner) = part
                .strip_prefix("files(")
                .and_then(|s| s.strip_suffix(')'))
            {
                query.show_files = true;
                for item in inner.split(',').map(str::trim) {
                    match item {
                        "size" => query.file_size = true,
                        "ext" | "exts" => query.file_ext = true,
                        _ => query.apply_filter(item),
                    }
                }
            }
        }

        if query.filter_exts.is_some()
            || query.filter_size_min > 0
            || query.filter_size_max < u64::MAX
        {
            query.prune_empty = true;
        }

        query.needs_size = query.dir_size
            || query.file_size
            || query.filter_size_min > 0
            || query.filter_size_max < u64::MAX;
        query.needs_ext_tracking =
            query.dir_exts || query.show_files || query.filter_exts.is_some();
        query
    }

    #[inline(always)]
    fn matches(&self, ext: &str, size: u64) -> bool {
        if size < self.filter_size_min || size > self.filter_size_max {
            return false;
        }
        if let Some(ref exts) = self.filter_exts {
            if !exts.contains(ext.trim_start_matches('.')) && !exts.contains(ext) {
                return false;
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Stats structures
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
struct FileLeaf {
    name: String,
    size_bytes: u64,
    ext: String,
    mtime: u64,
}

#[derive(Default, Clone)]
struct DirectStats {
    file_count: usize,
    dir_count: usize,
    size_bytes: u64,
    exts: FxHashMap<String, usize>,
    files: Vec<FileLeaf>,
    max_mtime: u64,
}

impl DirectStats {
    fn merge_from(&mut self, mut other_stats: DirectStats) {
        self.file_count += other_stats.file_count;
        self.dir_count += other_stats.dir_count;
        self.size_bytes += other_stats.size_bytes;
        self.max_mtime = self.max_mtime.max(other_stats.max_mtime);
        for (ext, count) in other_stats.exts.drain() {
            *self.exts.entry(ext).or_default() += count;
        }
        self.files.append(&mut other_stats.files);
    }
}

#[derive(Default, Clone)]
struct SubtreeStats {
    file_count: usize,
    dir_count: usize,
    size_bytes: u64,
    sorted_exts: Vec<(String, usize)>,
    max_mtime: u64,
}

impl SubtreeStats {
    fn add_direct(&mut self, direct_stats: &DirectStats) {
        self.file_count += direct_stats.file_count;
        self.dir_count += direct_stats.dir_count;
        self.size_bytes += direct_stats.size_bytes;
        self.max_mtime = self.max_mtime.max(direct_stats.max_mtime);
    }
}

// ---------------------------------------------------------------------------
// Worker (parallel walk)
// ---------------------------------------------------------------------------

type DirMap = FxHashMap<String, DirectStats>;

struct Worker {
    dirs: DirMap,
    sender: mpsc::Sender<DirMap>,
    target_dir: PathBuf,
    query: Query,
    last_parent_path: Option<PathBuf>,
    last_parent_str: String,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.sender.send(std::mem::take(&mut self.dirs));
    }
}

impl Worker {
    fn get_parent_key(&mut self, rel_path: &Path) -> String {
        let parent = rel_path.parent().unwrap_or_else(|| Path::new(""));
        if self.last_parent_path.as_deref() != Some(parent) {
            self.last_parent_path = Some(parent.to_path_buf());
            self.last_parent_str = parent.to_string_lossy().into_owned();
        }
        self.last_parent_str.clone()
    }

    fn process(&mut self, result: Result<ignore::DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = result else {
            return WalkState::Continue;
        };

        let path = entry.path();
        if path == self.target_dir {
            return WalkState::Continue;
        }

        let Ok(rel_path) = path.strip_prefix(&self.target_dir) else {
            return WalkState::Continue;
        };
        let Some(file_type) = entry.file_type() else {
            return WalkState::Continue;
        };

        if file_type.is_file() {
            let metadata = entry.metadata().ok();
            let size = if self.query.needs_size {
                metadata.as_ref().map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };

            let mtime = metadata
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);

            let ext = rel_path
                .extension()
                .map(|e| e.to_string_lossy())
                .unwrap_or(Cow::Borrowed("no_ext"));

            if !self.query.matches(ext.as_ref(), size) {
                return WalkState::Continue;
            }

            let parent = self.get_parent_key(rel_path);
            let stats = self.dirs.entry(parent).or_default();
            stats.file_count += 1;
            stats.size_bytes += size;
            stats.max_mtime = stats.max_mtime.max(mtime);

            if self.query.needs_ext_tracking {
                *stats.exts.entry(ext.to_string()).or_default() += 1;
                if self.query.show_files {
                    stats.files.push(FileLeaf {
                        name: entry.file_name().to_string_lossy().into_owned(),
                        size_bytes: size,
                        ext: ext.to_string(),
                        mtime,
                    });
                }
            }
        } else if file_type.is_dir() {
            let parent = self.get_parent_key(rel_path);
            self.dirs.entry(parent).or_default().dir_count += 1;

            // For directory itself, record its mtime
            let dir_mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);

            let self_dir_str = rel_path.to_string_lossy().into_owned();
            let self_stats = self.dirs.entry(self_dir_str).or_default();
            self_stats.max_mtime = self_stats.max_mtime.max(dir_mtime);
        }

        WalkState::Continue
    }
}

// ---------------------------------------------------------------------------
// Directory tree
// ---------------------------------------------------------------------------

#[derive(Default)]
struct DirNode {
    direct_stats: DirectStats,
    subtree_stats: SubtreeStats,
    children: FxHashMap<String, DirNode>,
}

impl DirNode {
    fn insert_directory(&mut self, dir_path: &str, stats: DirectStats) {
        self.subtree_stats.add_direct(&stats);

        let mut current = self;
        if !dir_path.is_empty() {
            for comp in Path::new(dir_path).components() {
                if let Component::Normal(part) = comp {
                    current = current
                        .children
                        .entry(part.to_string_lossy().into_owned())
                        .or_default();
                    current.subtree_stats.add_direct(&stats);
                }
            }
        }

        current.direct_stats.merge_from(stats);
    }
}

fn aggregate_exts(
    node: &mut DirNode,
    current_depth: usize,
    max_depth: Option<usize>,
    sort_mode: SortMode,
) -> FxHashMap<String, usize> {
    let mut total_exts: FxHashMap<String, usize> = FxHashMap::default();

    node.direct_stats
        .files
        .sort_unstable_by(|a, b| match sort_mode {
            SortMode::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortMode::Mtime => b
                .mtime
                .cmp(&a.mtime)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        });

    for child in node.children.values_mut() {
        for (ext, count) in aggregate_exts(child, current_depth + 1, max_depth, sort_mode) {
            *total_exts.entry(ext).or_default() += count;
        }
    }
    for (ext, count) in &node.direct_stats.exts {
        *total_exts.entry(ext.clone()).or_default() += *count;
    }

    // Only allocate and sort the vector if we are actually going to display it!
    let should_store = max_depth.is_none_or(|max| current_depth <= max);
    if should_store {
        let mut sorted_exts: Vec<_> = total_exts.iter().map(|(k, v)| (k.clone(), *v)).collect();
        sorted_exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        node.subtree_stats.sorted_exts = sorted_exts;
    }

    total_exts
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

fn write_size<W: Write>(output: &mut W, bytes: u64) -> io::Result<()> {
    let megabytes = bytes as f64 / (1024.0 * 1024.0);
    if megabytes >= 1.0 {
        return write!(output, "{:.1} Mb", megabytes);
    }
    let kilobytes = bytes as f64 / 1024.0;
    if kilobytes >= 1.0 {
        write!(output, "{:.1} Kb", kilobytes)
    } else {
        write!(output, "{} B", bytes)
    }
}

/// Manages the " [field1; field2]" bracket formatting for stat fields.
#[derive(Default)]
struct FieldWriter {
    wrote_anything: bool,
}

impl FieldWriter {
    fn write_separator_if_needed<W: Write>(&mut self, output: &mut W) -> io::Result<()> {
        if self.wrote_anything {
            write!(output, "; ")
        } else {
            self.wrote_anything = true;
            write!(output, " [")
        }
    }

    fn finish<W: Write>(self, output: &mut W) -> io::Result<()> {
        if self.wrote_anything {
            write!(output, "]")?;
        }
        Ok(())
    }
}

fn write_dir_stats<W: Write>(
    output: &mut W,
    stats: &SubtreeStats,
    query: &Query,
    depth: usize,
) -> io::Result<()> {
    let mut field_writer = FieldWriter::default();

    let should_show_dirs =
        query.dir_count && query.dir_count_max_depth.is_none_or(|max| depth <= max);
    if should_show_dirs {
        field_writer.write_separator_if_needed(output)?;
        write!(output, "dirs {}", stats.dir_count)?;
    }

    let should_show_files =
        query.file_count && query.file_count_max_depth.is_none_or(|max| depth <= max);
    if should_show_files {
        field_writer.write_separator_if_needed(output)?;
        write!(output, "files {}", stats.file_count)?;
    }

    let should_show_exts =
        query.dir_exts && query.dir_exts_max_depth.is_none_or(|max| depth <= max);

    if should_show_exts && !stats.sorted_exts.is_empty() {
        field_writer.write_separator_if_needed(output)?;
        for (index, (ext, count)) in stats.sorted_exts.iter().enumerate() {
            if index > 0 {
                write!(output, ", ")?;
            }
            if ext == "no_ext" {
                write!(output, "no_ext {}", count)?;
            } else {
                write!(output, "*.{} {}", ext, count)?;
            }
        }
    }

    let should_show_size =
        query.dir_size && query.dir_size_max_depth.is_none_or(|max| depth <= max);
    if should_show_size {
        field_writer.write_separator_if_needed(output)?;
        write_size(output, stats.size_bytes)?;
    }

    field_writer.finish(output)
}

fn write_file_stats<W: Write>(output: &mut W, leaf: &FileLeaf, query: &Query) -> io::Result<()> {
    let mut field_writer = FieldWriter::default();

    if query.file_size {
        field_writer.write_separator_if_needed(output)?;
        write_size(output, leaf.size_bytes)?;
    }
    if query.file_ext && leaf.ext != "no_ext" {
        field_writer.write_separator_if_needed(output)?;
        write!(output, "*{}", leaf.ext)?;
    }

    field_writer.finish(output)
}

fn print_tree<W: Write>(
    output: &mut W,
    name: &str,
    node: &DirNode,
    depth: usize,
    query: &Query,
    sort_mode: SortMode,
) -> io::Result<(usize, usize)> {
    if query.prune_empty && node.subtree_stats.file_count == 0 {
        return Ok((0, 0));
    }

    for _ in 0..depth {
        write!(output, "    ")?;
    }
    write!(output, "{}/", name)?;
    write_dir_stats(output, &node.subtree_stats, query, depth)?;
    writeln!(output)?;

    let mut printed_dirs = 1;
    let mut printed_files = 0;

    if query
        .filter_depth
        .is_some_and(|max_depth| depth >= max_depth)
    {
        return Ok((printed_dirs, printed_files));
    }

    let mut child_names: Vec<_> = node.children.keys().collect();
    child_names.sort_unstable_by(|a, b| match sort_mode {
        SortMode::Name => a.to_lowercase().cmp(&b.to_lowercase()),
        SortMode::Mtime => {
            let node_a = &node.children[*a];
            let node_b = &node.children[*b];
            node_b
                .subtree_stats
                .max_mtime
                .cmp(&node_a.subtree_stats.max_mtime)
                .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
        }
    });

    for child_name in child_names {
        let child_node = &node.children[child_name];
        let (d, f) = print_tree(output, child_name, child_node, depth + 1, query, sort_mode)?;
        printed_dirs += d;
        printed_files += f;
    }

    if query.show_files {
        for leaf in &node.direct_stats.files {
            for _ in 0..(depth + 1) {
                write!(output, "    ")?;
            }
            write!(output, "{}", leaf.name)?;
            write_file_stats(output, leaf, query)?;
            writeln!(output)?;
            printed_files += 1;
        }
    }

    Ok((printed_dirs, printed_files))
}

// ---------------------------------------------------------------------------
// LLM-friendly path validation
// ---------------------------------------------------------------------------

enum ToolError {
    Usage(String),
}

impl ToolError {
    fn code(&self) -> i32 {
        match self {
            ToolError::Usage(_) => 2,
        }
    }

    fn message(&self) -> &str {
        match self {
            ToolError::Usage(message) => message,
        }
    }
}

fn cleaned_display(path: &Path) -> String {
    path.display().to_string().replace(r"\\?\", "")
}

fn format_shell_path(path: &Path) -> String {
    let display = cleaned_display(path);
    if display.contains([' ', '\t']) {
        format!("\"{}\"", display.replace('"', "\\\""))
    } else {
        display
    }
}

fn nearest_existing_directory(path: &Path) -> Option<PathBuf> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if candidate.is_dir() {
            return Some(candidate.to_path_buf());
        }
        current = candidate.parent();
    }
    None
}

fn score_candidate(target_name: &str, candidate_name: &str) -> i32 {
    let target = target_name.to_ascii_lowercase();
    let candidate = candidate_name.to_ascii_lowercase();
    let target_stem = Path::new(target_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(target_name)
        .to_ascii_lowercase();
    let candidate_stem = Path::new(candidate_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(candidate_name)
        .to_ascii_lowercase();

    let mut score = (jaro_winkler(&target, &candidate) * 1000.0) as i32;
    score = score.max((jaro_winkler(&target, &candidate_stem) * 1000.0) as i32);
    score = score.max((jaro_winkler(&target_stem, &candidate) * 1000.0) as i32);

    if candidate == target {
        score += 400;
    }
    if candidate_stem == target || candidate_stem == target_stem {
        score += 300;
    }
    if candidate.starts_with(&target) || candidate_stem.starts_with(&target_stem) {
        score += 150;
    }
    if candidate.contains(&target) || candidate_stem.contains(&target_stem) {
        score += 50;
    }

    score
}

fn suggest_existing_path(path: &Path) -> Option<PathBuf> {
    let search_root = nearest_existing_directory(path)?;
    let missing_component = path
        .strip_prefix(&search_root)
        .ok()?
        .components()
        .next()?
        .as_os_str()
        .to_string_lossy()
        .into_owned();

    let mut best_candidate: Option<(i32, PathBuf)> = None;
    let entries = fs::read_dir(&search_root).ok()?;
    for entry in entries {
        let entry = entry.ok()?;
        let candidate_name = entry.file_name().to_string_lossy().into_owned();
        let score = score_candidate(&missing_component, &candidate_name);
        let candidate_path = entry.path();
        match &best_candidate {
            Some((best_score, _)) if *best_score >= score => {}
            _ => best_candidate = Some((score, candidate_path)),
        }
    }

    best_candidate
        .filter(|(score, _)| *score >= 880)
        .map(|(_, path)| path)
}

fn missing_directory_error(path: &Path) -> ToolError {
    let mut lines = vec![format!(
        "Error: Directory not found: {}",
        cleaned_display(path)
    )];

    if let Some(suggested) = suggest_existing_path(path) {
        lines.push(format!("Suggested path: {}", cleaned_display(&suggested)));
        if suggested.is_file() {
            lines.push(format!(
                "Hint: Suggested path is a file. Switch to direct file reading: {}",
                format_shell_path(&suggested)
            ));
        } else {
            lines.push(format!(
                "Hint: Retry with: {} {}",
                TOOL_COMMAND,
                format_shell_path(&suggested)
            ));
        }
    } else if let Some(existing_directory) = nearest_existing_directory(path) {
        lines.push(format!(
            "Hint: Retry on the nearest existing directory: {} {}",
            TOOL_COMMAND,
            format_shell_path(&existing_directory)
        ));
    }

    ToolError::Usage(lines.join("\n"))
}

fn file_instead_of_directory_error(path: &Path) -> ToolError {
    ToolError::Usage(format!(
        "Error: Expected directory, got file: {}\nHint: Read the file directly instead of running a structure pass.\nHint: Path to read directly: {}",
        cleaned_display(path),
        format_shell_path(path)
    ))
}

fn validate_target_directory(path: &str) -> Result<PathBuf, ToolError> {
    let original = PathBuf::from(path);
    if !original.exists() {
        return Err(missing_directory_error(&original));
    }

    if !original.is_dir() {
        return Err(file_instead_of_directory_error(&original));
    }

    Ok(original.canonicalize().unwrap_or(original))
}

fn executable_skill_root() -> Option<PathBuf> {
    let exe_path = std::env::current_exe().ok()?;
    let exe_dir = exe_path.parent()?;
    let dir_name = exe_dir.file_name()?.to_string_lossy();

    if dir_name.eq_ignore_ascii_case("scripts") {
        return exe_dir.parent().map(Path::to_path_buf);
    }

    if dir_name.eq_ignore_ascii_case("debug") || dir_name.eq_ignore_ascii_case("release") {
        let target_dir = exe_dir.parent()?;
        if target_dir
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("target"))
        {
            return target_dir.parent().map(Path::to_path_buf);
        }
    }

    Some(exe_dir.to_path_buf())
}

fn default_ignore_conf_path() -> Option<PathBuf> {
    executable_skill_root()
        .map(|root| root.join(DEFAULT_IGNORE_CONF_FILE))
        .filter(|path| path.is_file())
}

fn active_default_ignore_conf_path(
    unrestricted: bool,
    no_default_ignores: bool,
) -> Option<PathBuf> {
    if unrestricted || no_default_ignores {
        None
    } else {
        default_ignore_conf_path()
    }
}

// ---------------------------------------------------------------------------
// structure-analyzer-style CLI --ignore matching
// ---------------------------------------------------------------------------

#[derive(Default)]
struct CliIgnoreRules {
    exact_names: FxHashSet<String>,
    exact_relatives: FxHashSet<String>,
    suffix_names: Vec<String>,
    prefix_names: Vec<String>,
    glob_rules: Vec<GlobMatcher>,
}

impl CliIgnoreRules {
    fn is_empty(&self) -> bool {
        self.exact_names.is_empty()
            && self.exact_relatives.is_empty()
            && self.suffix_names.is_empty()
            && self.prefix_names.is_empty()
            && self.glob_rules.is_empty()
    }
}

fn normalize_pattern(pattern: &str) -> String {
    let normalized = pattern.trim().replace('\\', "/");
    let normalized = normalized
        .strip_prefix("./")
        .unwrap_or(&normalized)
        .to_string();
    normalized
        .strip_prefix('/')
        .unwrap_or(&normalized)
        .to_string()
}

fn normalize_ignore_key(value: &str) -> String {
    if cfg!(windows) {
        value.to_ascii_lowercase()
    } else {
        value.to_string()
    }
}

fn contains_glob_meta(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', ']'])
}

fn compile_pattern_rules(patterns: &[String]) -> Result<CliIgnoreRules, ToolError> {
    let mut rules = CliIgnoreRules::default();
    let mut invalid_patterns = Vec::new();

    for pattern in patterns {
        let normalized = normalize_pattern(pattern);
        if normalized.is_empty() {
            continue;
        }

        let has_path_separator = normalized.contains('/');
        if !contains_glob_meta(&normalized) {
            if has_path_separator {
                rules
                    .exact_relatives
                    .insert(normalize_ignore_key(&normalized));
            } else {
                rules.exact_names.insert(normalize_ignore_key(&normalized));
            }
            continue;
        }

        if !has_path_separator {
            let wildcard_count = normalized.chars().filter(|c| *c == '*').count();
            let has_complex_glob = normalized.contains(['?', '[', ']']);
            if !has_complex_glob && wildcard_count == 1 {
                if let Some(suffix) = normalized.strip_prefix('*') {
                    rules.suffix_names.push(normalize_ignore_key(suffix));
                    continue;
                }
                if let Some(prefix) = normalized.strip_suffix('*') {
                    rules.prefix_names.push(normalize_ignore_key(prefix));
                    continue;
                }
            }
        }

        match GlobBuilder::new(&normalized)
            .case_insensitive(cfg!(windows))
            .build()
        {
            Ok(glob) => rules.glob_rules.push(glob.compile_matcher()),
            Err(error) => invalid_patterns.push(format!("{normalized}: {error}")),
        }
    }

    if !invalid_patterns.is_empty() {
        return Err(ToolError::Usage(format!(
            "Error: Invalid ignore pattern: {}\nHint: Retry with a valid glob, for example: {} . --ignore dist",
            invalid_patterns.join(" | "),
            TOOL_COMMAND
        )));
    }

    Ok(rules)
}

fn matches_pattern_rules(
    path: &Path,
    root: &Path,
    file_name: &str,
    rules: &CliIgnoreRules,
) -> bool {
    let file_name_key = normalize_ignore_key(file_name);
    if rules.exact_names.contains(&file_name_key)
        || rules
            .suffix_names
            .iter()
            .any(|suffix| file_name_key.ends_with(suffix))
        || rules
            .prefix_names
            .iter()
            .any(|prefix| file_name_key.starts_with(prefix))
    {
        return true;
    }

    let relative = path.strip_prefix(root).ok();
    if !rules.exact_relatives.is_empty() {
        if let Some(relative_path) = relative {
            let relative_key =
                normalize_ignore_key(&relative_path.to_string_lossy().replace('\\', "/"));
            if rules.exact_relatives.contains(&relative_key) {
                return true;
            }
        }
    }

    rules.glob_rules.iter().any(|rule| {
        rule.is_match(Path::new(file_name))
            || relative.is_some_and(|relative_path| rule.is_match(relative_path))
    })
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

struct RunTask {
    path: String,
    query_string: String,
    query: Query,
}

fn print_help() {
    println!("Structure Analyzer - LLM-friendly project structure map and query engine");
    println!("Usage: structure-analyzer [PATH]... [OPTIONS]");
    println!();
    println!("Options:");
    println!("  -h, --help           Show this help message");
    println!("  -q, --query          Apply a GraphQL-style query to the preceding paths");
    println!("  -u, --unrestricted   Disable ignore files (.gitignore, .ignore, .ignore_conf)");
    println!("      --no-gitignore   Disable .gitignore and .ignore files");
    println!("      --no-default-ignores");
    println!("                         Disable .ignore_conf files");
    println!("      --ignore         Add an ignore glob for this run (repeatable)");
    println!("      --sort           Sort mode: mtime (default) or name");
    println!("      --count-files    Print only the visible file count, with ignore rules applied");
    println!();
    println!("Features:");
    println!("  - Default output summarizes directories without rendering every file.");
    println!("  - Query output can aggregate counts, sizes, extensions, filters, and file leaves.");
    println!(
        "  - Supports standard `.gitignore`, `.ignore`, and gitignore-style `.ignore_conf` files."
    );
    println!();
    println!("Query Syntax: entity(projection, filter) [; entity(...) ]");
    println!("  Entities:");
    println!("    dirs()   - Controls directory aggregation and rendering");
    println!("    files()  - Controls file rendering (leaf nodes)");
    println!();
    println!("  Projections (What to show):");
    println!("    dir_count  - Aggregate count of subdirectories");
    println!("    file_count - Aggregate count of files");
    println!("    size       - Aggregate size of the directory/file");
    println!("    exts       - Aggregate list of file extensions");
    println!("    prune      - Hide directories that contain no matching files");
    println!();
    println!("  Format Modifiers (Depth limits for rendering):");
    println!("    You can limit rendering depth for any projection in dirs():");
    println!("    dir_count=N, file_count=N, size=N, exts=N (where N is depth: 0=root)");
    println!();
    println!("  Filters (What to include in calculation):");
    println!("    ext=cpp|rs - Include only specific extensions (no dots)");
    println!("    size=1k..  - Include only files matching size range (>1k, <5m, 1k..5m)");
    println!("    depth=N    - Filter out everything deeper than N");
    println!();
    println!("Examples:");
    println!("  1. Summarize a repo before choosing files to read:");
    println!("     structure-analyzer . --ignore dist --ignore coverage");
    println!();
    println!("  2. Show root-level facts without expanding every subtree:");
    println!("     structure-analyzer . -q \"dirs(dir_count=0, file_count=0, size=0, exts=0)\"");
    println!();
    println!("  3. Analyze the same directory twice with different filters:");
    println!("     structure-analyzer src -q \"dirs(file_count, ext=rs); files(size, ext=rs)\" src -q \"dirs(file_count, ext=toml); files(size, ext=toml)\"");
}

fn add_default_ignore_to_walk_builder(
    builder: &mut WalkBuilder,
    target_path: &Path,
    default_ignore_conf_path: Option<&Path>,
) -> Result<(), ToolError> {
    let Some(ignore_conf_path) = default_ignore_conf_path else {
        return Ok(());
    };

    builder.current_dir(target_path);
    if let Some(error) = builder.add_ignore(ignore_conf_path) {
        return Err(ToolError::Usage(format!(
            "Error: Invalid ignore file: {error}\nHint: Fix the ignore file or retry with: {} {} --no-default-ignores",
            TOOL_COMMAND,
            format_shell_path(target_path)
        )));
    }

    Ok(())
}

fn main() {
    let start_time = Instant::now();

    let mut tasks: Vec<RunTask> = Vec::new();
    let mut pending_paths: Vec<String> = Vec::new();
    let mut unrestricted = false;
    let mut count_files = false;
    let mut no_gitignore = false;
    let mut no_default_ignores = false;
    let mut sort_mode = SortMode::Mtime;
    let mut cli_ignore_patterns: Vec<String> = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            print_help();
            return;
        } else if arg == "-u" || arg == "--unrestricted" {
            unrestricted = true;
        } else if arg == "--no-gitignore" {
            no_gitignore = true;
        } else if arg == "--no-default-ignores" {
            no_default_ignores = true;
        } else if arg == "--ignore" {
            cli_ignore_patterns.push(args.next().unwrap_or_default());
        } else if arg == "--sort" {
            sort_mode = args
                .next()
                .and_then(|value| SortMode::parse(&value))
                .unwrap_or(SortMode::Mtime);
        } else if arg == "--count-files" {
            count_files = true;
        } else if arg == "-q" || arg == "--query" {
            let query_string = args.next().unwrap_or_default();
            let query = Query::parse(&query_string);
            let paths = if pending_paths.is_empty() {
                vec![".".to_string()]
            } else {
                std::mem::take(&mut pending_paths)
            };
            for path in paths {
                tasks.push(RunTask {
                    path,
                    query_string: query_string.clone(),
                    query: query.clone(),
                });
            }
        } else if arg.starts_with('-') {
            eprintln!(
                "Error: Unknown option: {}\nHint: Retry with: {} --help",
                arg, TOOL_COMMAND
            );
            process::exit(2);
        } else {
            pending_paths.push(arg);
        }
    }

    for path in pending_paths {
        let default_query_string = if count_files {
            COUNT_FILES_QUERY
        } else {
            DEFAULT_QUERY
        };
        tasks.push(RunTask {
            path,
            query_string: default_query_string.to_string(),
            query: Query::parse(default_query_string),
        });
    }
    if tasks.is_empty() {
        let default_query_string = if count_files {
            COUNT_FILES_QUERY
        } else {
            DEFAULT_QUERY
        };
        tasks.push(RunTask {
            path: ".".to_string(),
            query_string: default_query_string.to_string(),
            query: Query::parse(default_query_string),
        });
    }

    for task in tasks {
        let target_path = match validate_target_directory(&task.path) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("{}", error.message());
                process::exit(error.code());
            }
        };
        let cli_ignore_rules = match compile_pattern_rules(&cli_ignore_patterns) {
            Ok(rules) => rules,
            Err(error) => {
                eprintln!("{}", error.message());
                process::exit(error.code());
            }
        };
        let default_ignore_conf_path =
            active_default_ignore_conf_path(unrestricted, no_default_ignores);

        let query = task.query;
        let query_string = task.query_string;

        let (sender, receiver) = mpsc::channel::<DirMap>();

        let mut builder = WalkBuilder::new(&target_path);
        builder
            .hidden(false)
            .ignore(!unrestricted && !no_gitignore)
            .git_ignore(!unrestricted && !no_gitignore)
            .git_global(false)
            .git_exclude(!unrestricted && !no_gitignore)
            .threads(
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(0),
            );
        if let Err(error) = add_default_ignore_to_walk_builder(
            &mut builder,
            &target_path,
            default_ignore_conf_path.as_deref(),
        ) {
            eprintln!("{}", error.message());
            process::exit(error.code());
        }
        if !unrestricted && !no_default_ignores {
            builder.add_custom_ignore_filename(".ignore_conf");
        }
        if !cli_ignore_rules.is_empty() {
            let filter_root = target_path.clone();
            let filter_rules = Arc::new(cli_ignore_rules);
            builder.filter_entry(move |entry| {
                if entry.path() == filter_root {
                    return true;
                }
                let file_name = entry.file_name().to_string_lossy();
                !matches_pattern_rules(
                    entry.path(),
                    &filter_root,
                    file_name.as_ref(),
                    &filter_rules,
                )
            });
        }

        builder.build_parallel().run(|| {
            let mut worker = Worker {
                dirs: FxHashMap::default(),
                sender: sender.clone(),
                target_dir: target_path.clone(),
                query: query.clone(),
                last_parent_path: None,
                last_parent_str: String::new(),
            };
            Box::new(move |result| worker.process(result))
        });
        drop(sender);

        let mut merged_directories: DirMap = FxHashMap::default();
        for local_dirs in receiver {
            for (dir_path, stats) in local_dirs {
                merged_directories
                    .entry(dir_path)
                    .or_default()
                    .merge_from(stats);
            }
        }

        let mut root_node = DirNode::default();
        for (dir_path, stats) in merged_directories {
            root_node.insert_directory(&dir_path, stats);
        }

        let stdout = io::stdout();
        let mut output = io::BufWriter::new(stdout.lock());

        if count_files {
            writeln!(output, "{}", root_node.subtree_stats.file_count).unwrap();
            continue;
        }

        aggregate_exts(&mut root_node, 0, query.dir_exts_max_depth, sort_mode);

        let root_name = target_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Root".to_string());

        writeln!(output, "Structure Analyzer for: {}", target_path.display()).unwrap();
        writeln!(output, "Query: {}", query_string).unwrap();
        writeln!(output, "--------------------------------------------------").unwrap();

        let (printed_dirs, printed_files) =
            print_tree(&mut output, &root_name, &root_node, 0, &query, sort_mode).unwrap();

        let total_dirs = root_node.subtree_stats.dir_count;
        let total_files = root_node.subtree_stats.file_count;
        let hidden_dirs = total_dirs.saturating_sub(printed_dirs);
        let hidden_files = total_files.saturating_sub(printed_files);

        writeln!(output, "--------------------------------------------------").unwrap();
        writeln!(
            output,
            "Total scanned: {} files, {} directories.",
            total_files, total_dirs
        )
        .unwrap();
        if hidden_files > 0 {
            writeln!(output, "Files counted but not shown individually: {}", hidden_files).unwrap();
        }
        if hidden_dirs > 0 {
            writeln!(
                output,
                "Directories counted but not shown because of depth: {}",
                hidden_dirs
            )
            .unwrap();
            writeln!(
                output,
                "Visible roots are only a frontier, not a conclusion. Name the next narrower subtree before stopping."
            )
            .unwrap();
        }
        writeln!(output, "Time: {} ms", start_time.elapsed().as_millis()).unwrap();
        writeln!(output).unwrap();
    }
}
