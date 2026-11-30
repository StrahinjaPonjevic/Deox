use crate::protect::{resolve, ScanGuard};
use crate::report::{Category, Confidence, Finding};
use crate::scan::Index;
use anyhow::{anyhow, Context, Result};
use directories::ProjectDirs;
use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const BUILTIN: &str = include_str!("../rules/categories.toml");
const SECS_PER_DAY: u64 = 86_400;

#[derive(Deserialize)]
struct RawFile {
    rule: Vec<RawRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    name: String,
    category: Category,
    confidence: Confidence,
    path_glob: String,
    #[serde(default)]
    kind: Kind,
    #[serde(default)]
    min_age_days: u64,
    /// In units of 1024 × 1024 bytes.
    #[serde(default)]
    min_size_mb: u64,
    /// Paths the rule leaves alone although `path_glob` matches them.
    #[serde(default)]
    exclude_glob: Option<String>,
    /// Leaves out files another program has open. For `file` rules.
    #[serde(default)]
    skip_in_use: bool,
    /// File names of which one has to lie beside a matched folder, such as a project file next
    /// to its build output. For `dir` rules.
    #[serde(default)]
    beside_glob: Option<String>,
    reason: String,
}

/// What a rule matches: single files, or whole directories reported as one finding.
#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    File,
    Dir,
}

struct Rule {
    name: String,
    category: Category,
    confidence: Confidence,
    min_age: Duration,
    min_size: u64,
    exclude: Option<GlobMatcher>,
    skip_in_use: bool,
    beside: Option<GlobMatcher>,
    reason: String,
}

impl Rule {
    /// [`Rule::beside`] for a folder the scan has not covered the surroundings of: asks the disk.
    fn neighbour_on_disk(&self, folder: &Path) -> bool {
        let Some(beside) = &self.beside else { return true };
        let around = folder.parent().and_then(|parent| fs::read_dir(parent).ok());
        around.is_some_and(|mut entries| {
            entries.any(|e| e.is_ok_and(|e| beside.is_match(Path::new(&e.file_name()))))
        })
    }

    /// Whether the conditions beyond the path glob hold: size, time of the last change, exclusion.
    fn offers(&self, path: &Path, size: u64, changed: Option<SystemTime>, now: SystemTime) -> bool {
        size >= self.min_size
            && changed.is_some_and(|c| now.duration_since(c).unwrap_or_default() >= self.min_age)
            && !self.exclude.as_ref().is_some_and(|exclude| exclude.is_match(path))
    }
}

/// Rules of one kind, matched against a path all at once. The first that matches wins.
struct RuleSet {
    rules: Vec<Rule>,
    /// The glob of each rule, in the same order.
    globs: GlobSet,
}

impl RuleSet {
    fn new(compiled: Vec<(Rule, Glob)>) -> Result<Self> {
        let mut globs = GlobSetBuilder::new();
        let rules = compiled
            .into_iter()
            .map(|(rule, glob)| {
                globs.add(glob);
                rule
            })
            .collect();
        Ok(RuleSet { rules, globs: globs.build().context("the rule globs cannot be combined")? })
    }

    /// `hits` is scratch space, so that matching many paths does not allocate.
    fn first_match(&self, path: &Path, hits: &mut Vec<usize>) -> Option<&Rule> {
        self.globs.matches_into(path, hits);
        hits.iter().min().map(|&i| &self.rules[i])
    }
}

pub struct Rules {
    files: RuleSet,
    dirs: RuleSet,
}

/// The rules of a file, ready to be combined, each with its path glob.
#[derive(Default)]
struct Compiled {
    files: Vec<(Rule, Glob)>,
    dirs: Vec<(Rule, Glob)>,
}

fn parse_rules(text: &str) -> Result<Compiled> {
    let raw: RawFile = toml::from_str(text).context("invalid rules file")?;
    let mut compiled = Compiled::default();
    for rule in raw.rule {
        match rule.kind {
            Kind::File => compiled.files.push(compile(rule)?),
            Kind::Dir => compiled.dirs.push(compile(rule)?),
        }
    }
    Ok(compiled)
}

/// Marks a rule as the user's own: the reason says whose it is, and nothing is preselected.
fn as_users((mut rule, glob): (Rule, Glob)) -> (Rule, Glob) {
    if rule.confidence == Confidence::Safe {
        rule.confidence = Confidence::Review;
    }
    rule.reason = format!("Your rule \"{}\": {}", rule.name, rule.reason);
    (rule, glob)
}

/// `%LOCALAPPDATA%\Deox\data\rules`, beside the action log.
pub fn default_rules_folder() -> Option<PathBuf> {
    ProjectDirs::from("", "", "Deox").map(|d| d.data_local_dir().join("rules"))
}

/// A directory matched by a `dir` rule, with what lies inside it.
struct Artifact<'a> {
    rule: &'a Rule,
    size: u64,
    newest: Option<SystemTime>,
}

impl Rules {
    /// The rule set shipped with Deox.
    pub fn builtin() -> Result<Self> {
        Self::from_toml(BUILTIN)
    }

    pub fn from_toml(text: &str) -> Result<Self> {
        Self::combine(parse_rules(text)?)
    }

    /// The user's own rules, from every `.toml` file in `folder` in the order of the file names.
    /// A file with a mistake is left out as a whole and named in the returned messages.
    ///
    /// What they find is never preselected: a rule that says `Safe` counts as `Review`.
    pub fn from_user_folder(folder: &Path) -> (Self, Vec<String>) {
        let (mut all, mut problems) = (Compiled::default(), Vec::new());
        let paths = fs::read_dir(folder).and_then(|entries| entries.map(|e| e.map(|e| e.path())).collect());
        let mut paths: Vec<PathBuf> = match paths {
            Ok(paths) => paths,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                problems.push(format!("{}: {e}", folder.display()));
                Vec::new()
            }
        };
        paths.retain(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")));
        paths.sort();
        for path in paths {
            let file = fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|text| parse_rules(&text));
            match file {
                Ok(file) => {
                    all.files.extend(file.files.into_iter().map(as_users));
                    all.dirs.extend(file.dirs.into_iter().map(as_users));
                }
                Err(e) => problems.push(format!("{}: {e:#}", path.display())),
            }
        }
        let rules = Self::combine(all).or_else(|e| {
            problems.push(format!("{e:#}"));
            Self::combine(Compiled::default())
        });
        (rules.expect("no rules always combine"), problems)
    }

    fn combine(compiled: Compiled) -> Result<Self> {
        Ok(Rules { files: RuleSet::new(compiled.files)?, dirs: RuleSet::new(compiled.dirs)? })
    }

    /// Every rule: its name, category and reason.
    pub fn list(&self) -> impl Iterator<Item = (&str, Category, &str)> {
        let all = self.files.rules.iter().chain(&self.dirs.rules);
        all.map(|rule| (rule.name.as_str(), rule.category, rule.reason.as_str()))
    }

    /// Appends what these rules find to `findings`, leaving out the paths already listed there.
    pub fn add_to(&self, findings: &mut Vec<Finding>, index: &Index, now: SystemTime) {
        // Without rules there is no reason to go through every file again.
        if self.files.rules.is_empty() && self.dirs.rules.is_empty() {
            return;
        }
        let found = self.evaluate(index, now);
        let listed: HashSet<&Path> = findings.iter().map(|f| f.path.as_path()).collect();
        let fresh: Vec<Finding> = found.into_iter().filter(|f| !listed.contains(f.path.as_path())).collect();
        findings.extend(fresh);
    }

    /// Turns an index into findings. `now` is a parameter so age checks are testable.
    /// Protected paths never produce a finding, whatever the rules say.
    pub fn evaluate(&self, index: &Index, now: SystemTime) -> Vec<Finding> {
        let dirs = index.dir_paths();
        let guard = ScanGuard::new(&index.root);
        let mut findings = Vec::new();
        let (mut path, mut hits) = (PathBuf::new(), Vec::new());
        for file in &index.files {
            path.clone_from(&dirs[file.dir as usize]);
            path.push(&*file.name);
            if let Some(rule) = self.files.first_match(&path, &mut hits) {
                if rule.offers(&path, file.size, file.modified, now)
                    && !guard.protects(&path)
                    && !(rule.skip_in_use && in_use(&path))
                {
                    findings.push(finding(rule, path.clone(), file.size, file.modified));
                }
            }
        }

        let enclosing = enclosing_artifacts(index, &dirs, &self.dirs);
        let outside = newest_outside(index, &enclosing);
        for (root, a) in find_artifacts(index, &enclosing) {
            // Active if the artifact itself or anything beside it changed recently.
            let beside = index.dirs[root].parent.and_then(|parent| outside[parent as usize]);
            if a.rule.offers(&dirs[root], a.size, beside.max(a.newest), now) && !guard.protects(&dirs[root]) {
                findings.push(finding(a.rule, dirs[root].clone(), a.size, None));
            }
        }
        findings
    }
}

/// Whether another program has the file open. Asked by opening it without sharing, for an instant.
/// Moving a file that is open is usually refused, so offering it would only end in a failure.
fn in_use(path: &Path) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let alone = OpenOptions::new().read(true).share_mode(0).open(path);
    alone.is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// The position of a folder matched by a `dir` rule, and that rule.
type Match<'r> = Option<(usize, &'r Rule)>;

/// For each folder in the index, the outermost folder at or above it that a `dir` rule matches.
fn enclosing_artifacts<'r>(index: &Index, dirs: &[PathBuf], rules: &'r RuleSet) -> Vec<Match<'r>> {
    let mut hits = Vec::new();
    // A scan that starts at or inside a matched directory has not seen the project around it,
    // possibly not even the whole directory, so nothing in it can be judged inactive.
    let around_root = index.root.ancestors();
    if around_root.into_iter().any(|dir| rules.first_match(dir, &mut hits).is_some_and(|r| r.neighbour_on_disk(dir))) {
        return vec![None; dirs.len()];
    }
    let mut matched: Vec<Option<&Rule>> = dirs.iter().map(|path| rules.first_match(path, &mut hits)).collect();
    require_neighbours(index, &mut matched);
    // A folder counts only below one that was read completely: elsewhere either it, or what lies
    // around it, is partly unknown.
    for (matched, path) in matched.iter_mut().zip(dirs) {
        if matched.is_some() && !index.parts.iter().any(|part| path != part && path.starts_with(part)) {
            *matched = None;
        }
    }
    let in_dot_folder = index.in_dot_folder();
    let mut enclosing: Vec<Match> = Vec::with_capacity(dirs.len());
    enclosing.push(None);
    for (id, dir) in index.dirs.iter().enumerate().skip(1) {
        let parent = dir.parent.map_or(0, |parent| parent as usize);
        // A match inside a dot folder (an editor extension's dependencies, say) is part of a tool,
        // while a dot folder that matches by itself, such as `.venv`, is a project's own.
        let found = enclosing[parent].or_else(|| {
            let rule = matched[id].filter(|_| !in_dot_folder[parent]);
            rule.map(|rule| (id, rule))
        });
        enclosing.push(found);
    }
    enclosing
}

/// Drops the matches whose rule wants a certain file beside the folder, where there is none.
fn require_neighbours(index: &Index, matched: &mut [Option<&Rule>]) {
    // For each folder, the matched folders directly inside it that depend on one of its files.
    let mut waiting: HashMap<u32, Vec<usize>> = HashMap::new();
    for (id, rule) in matched.iter().enumerate() {
        if let (Some(_), Some(parent)) = (rule.and_then(|r| r.beside.as_ref()), index.dirs[id].parent) {
            waiting.entry(parent).or_default().push(id);
        }
    }
    let mut found = vec![false; matched.len()];
    for file in &index.files {
        for &id in waiting.get(&file.dir).into_iter().flatten() {
            let beside = matched[id].and_then(|rule| rule.beside.as_ref());
            found[id] |= beside.is_some_and(|beside| beside.is_match(Path::new(&file.name)));
        }
    }
    for &id in waiting.values().flatten() {
        if !found[id] {
            matched[id] = None;
        }
    }
}

/// Sums the files under each matched folder.
fn find_artifacts<'r>(index: &Index, enclosing: &[Match<'r>]) -> HashMap<usize, Artifact<'r>> {
    let mut artifacts = HashMap::new();
    for file in &index.files {
        if let Some((root, rule)) = enclosing[file.dir as usize] {
            let a = artifacts.entry(root).or_insert(Artifact { rule, size: 0, newest: None });
            a.size += file.size;
            a.newest = a.newest.max(file.modified);
        }
    }
    artifacts
}

/// The newest change at or below each folder, leaving out what lies in matched folders.
fn newest_outside(index: &Index, enclosing: &[Match]) -> Vec<Option<SystemTime>> {
    let mut newest = vec![None; index.dirs.len()];
    for file in &index.files {
        let dir = file.dir as usize;
        if enclosing[dir].is_none() {
            newest[dir] = newest[dir].max(file.modified);
        }
    }
    // Parents come before their subfolders, so walking backwards carries each time all the way up.
    for (id, dir) in index.dirs.iter().enumerate().rev() {
        if let Some(parent) = dir.parent {
            newest[parent as usize] = newest[parent as usize].max(newest[id]);
        }
    }
    newest
}

fn finding(rule: &Rule, path: PathBuf, size: u64, modified: Option<SystemTime>) -> Finding {
    Finding {
        path,
        size,
        modified,
        category: rule.category,
        confidence: rule.confidence,
        rule: rule.name.clone(),
        reason: rule.reason.clone(),
        uninstall: None,
        kept: None,
    }
}

fn compile(raw: RawRule) -> Result<(Rule, Glob)> {
    let glob = parse_glob(&raw.name, "path_glob", &raw.path_glob)?;
    let exclude = raw.exclude_glob.as_deref().map(|text| parse_glob(&raw.name, "exclude_glob", text)).transpose()?;
    // Silently ignoring it on a file rule would offer far more than the rule's author meant.
    if raw.kind == Kind::File && raw.beside_glob.is_some() {
        return Err(anyhow!("rule '{}': beside_glob is only for rules with kind = \"dir\"", raw.name));
    }
    let beside = raw.beside_glob.as_deref().map(|text| parse_glob(&raw.name, "beside_glob", text)).transpose()?;
    let rule = Rule {
        name: raw.name,
        category: raw.category,
        confidence: raw.confidence,
        min_age: Duration::from_secs(raw.min_age_days * SECS_PER_DAY),
        min_size: raw.min_size_mb.saturating_mul(1 << 20),
        exclude: exclude.map(|glob| glob.compile_matcher()),
        skip_in_use: raw.skip_in_use,
        beside: beside.map(|glob| glob.compile_matcher()),
        reason: raw.reason,
    };
    Ok((rule, glob))
}

/// `field` names the entry of `rule` that holds the glob, for the error message.
fn parse_glob(rule: &str, field: &str, text: &str) -> Result<Glob> {
    let pattern = expand(text).with_context(|| format!("rule '{rule}'"))?;
    GlobBuilder::new(&pattern)
        .case_insensitive(true)
        .build()
        .with_context(|| format!("rule '{rule}': invalid {field} '{text}'"))
}

/// Globs use `/` as the separator. Paths being matched are converted by the glob library itself.
fn glob_str(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Expands `%VAR%` to the resolved path of the variable. Resolving matters because
/// variables such as `%TEMP%` may hold a short 8.3 name that the scanner never reports.
fn expand(glob: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = glob;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start].replace('\\', "/"));
        let after = &rest[start + 1..];
        let end = after.find('%').ok_or_else(|| anyhow!("unterminated '%' in '{glob}'"))?;
        let var = &after[..end];
        let value = env::var_os(var).ok_or_else(|| anyhow!("environment variable %{var}% is not set"))?;
        out.push_str(&escape(&glob_str(&resolve(Path::new(&value)))));
        rest = &after[end + 1..];
    }
    out.push_str(&rest.replace('\\', "/"));
    Ok(out)
}

/// Makes glob metacharacters in a literal path (e.g. a user name with `[`) match themselves.
fn escape(literal: &str) -> String {
    literal.chars().map(|c| if "[{}*?,".contains(c) { format!("[{c}]") } else { c.to_string() }).collect()
}
