//! a project on disk: its configuration, its files and the packages installed beside it

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Deserialize;

use crate::extract::extract;
use crate::ir::Module;
use crate::know::{Knowledge, Level, parse_raises};

/// which functions an exception may not leave uncaught
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Roots {
    /// the ones nothing in the project calls: mains, handlers, the public api nobody uses inside
    #[default]
    Uncalled,
    /// and every public function, since anyone may call those
    Public,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Override {
    pub paths: Vec<String>,
    pub level: Level,
}

/// `[tool.raiseattention]` in pyproject.toml, or all of raiseattention.toml
#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub level: Level,
    pub roots: Roots,
    /// globs of files to leave out, from the project root
    pub exclude: Vec<String>,
    /// read test files too. a test that lets an exception out is a test failing, so they're left out
    pub tests: bool,
    /// exception classes that may escape
    pub allow: Vec<String>,
    /// read the source of installed packages and the standard library to see what they raise
    pub external: bool,
    pub venv: Option<PathBuf>,
    pub overrides: Vec<Override>,
    /// globs of the project's own .pyras files, from the project root
    pub knowledge: Vec<String>,
    /// what callables raise, written as in a .pyras file: `"pkg.fetch" = "FetchError"`
    pub raises: BTreeMap<String, String>,
    /// the oldest python the project runs on: `python = "3.11"`, or else the lower bound
    /// of `requires-python`, or else the python of its virtual environment. linking takes
    /// `OLDEST_PYTHON` when none of them say
    #[serde(deserialize_with = "version")]
    pub python: Option<(u8, u8)>,
    /// the newest python the project runs on, from an upper bound in `requires-python`.
    /// most projects have none, and then anything newer may happen
    #[serde(skip)]
    pub newest: Option<(u8, u8)>,
}

/// the oldest python still getting security fixes, for a project that doesn't say which
/// it runs on. it's the one most likely to be running something old
pub const OLDEST_PYTHON: (u8, u8) = (3, 11);

/// `python = "3.11"`. a toml number won't do, since `3.10` would read as 3.1
fn version<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<(u8, u8)>, D::Error> {
    let text = String::deserialize(from)?;
    let mut parts = text.split('.');

    let parsed = match (parts.next(), parts.next(), parts.next()) {
        (Some(major), Some(minor), None) => major.parse().ok().zip(minor.parse().ok()),
        _ => None,
    };
    parsed.map(Some).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "python needs a version like \"3.11\", not \"{text}\""
        ))
    })
}

impl Default for Config {
    fn default() -> Config {
        Config {
            level: Level::Normal,
            roots: Roots::Uncalled,
            exclude: Vec::new(),
            tests: false,
            allow: Vec::new(),
            external: true,
            venv: None,
            overrides: Vec::new(),
            knowledge: Vec::new(),
            raises: BTreeMap::new(),
            python: None,
            newest: None,
        }
    }
}

impl Config {
    /// the configuration of the project at `root`, or the defaults if it has none
    pub fn load(root: &Path) -> Result<Config, String> {
        let own = root.join("raiseattention.toml");
        let shared = root.join("pyproject.toml");

        // a pyproject.toml that's broken elsewhere is someone else's to report
        let project = std::fs::read_to_string(&shared)
            .ok()
            .and_then(|text| toml::from_str::<toml::Table>(&text).ok());
        let required = project
            .as_ref()
            .and_then(|table| table.get("project")?.get("requires-python")?.as_str())
            .and_then(oldest_python);
        let newest = project
            .as_ref()
            .and_then(|table| table.get("project")?.get("requires-python")?.as_str())
            .and_then(newest_python);

        let config = if let Ok(text) = std::fs::read_to_string(&own) {
            toml::from_str(&text).map_err(|error| format!("{}: {error}", own.display()))?
        } else if let Some(config) = project
            .as_ref()
            .and_then(|table| table.get("tool")?.get("raiseattention"))
        {
            config
                .clone()
                .try_into()
                .map_err(|error| format!("{}: [tool.raiseattention]: {error}", shared.display()))?
        } else {
            Config::default()
        };

        let python = config
            .python
            .or(required)
            .or_else(|| venv_python(root, &config));
        Ok(Config {
            python,
            newest,
            ..config
        })
    }
}

/// the oldest python a `requires-python` lets in: `>=3.10`, `~=3.11`, `>=3.9,<4`, `==3.12.*`
fn oldest_python(specifier: &str) -> Option<(u8, u8)> {
    specifier
        .split(',')
        .filter_map(|clause| {
            let version = clause
                .trim()
                .strip_prefix(">=")
                .or_else(|| clause.trim().strip_prefix("~="))
                .or_else(|| clause.trim().strip_prefix("=="))
                .or_else(|| clause.trim().strip_prefix('>'))?;
            let mut parts = version.trim().split('.');
            Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
        })
        .max()
}

/// the newest python a `requires-python` lets in, if it has an upper bound that names a
/// minor version: `<3.14`, `<=3.13`, `==3.13.*`, `~=3.13.2`
fn newest_python(specifier: &str) -> Option<(u8, u8)> {
    specifier
        .split(',')
        .filter_map(|clause| {
            let clause = clause.trim();
            let parse = |version: &str| -> Option<(u8, u8, usize)> {
                let parts: Vec<&str> = version.trim().split('.').collect();
                Some((
                    parts.first()?.parse().ok()?,
                    parts.get(1)?.parse().ok()?,
                    parts.len(),
                ))
            };

            if let Some(version) = clause.strip_prefix("<=") {
                let (major, minor, _) = parse(version)?;
                Some((major, minor))
            } else if let Some(version) = clause.strip_prefix('<') {
                // `<3.14` stops short of 3.14, `<3.14.2` doesn't
                let (major, minor, parts) = parse(version)?;
                match parts {
                    2 => Some((major, minor.checked_sub(1)?)),
                    _ => Some((major, minor)),
                }
            } else if let Some(version) = clause.strip_prefix("==") {
                let (major, minor, _) = parse(version)?;
                Some((major, minor))
            } else if let Some(version) = clause.strip_prefix("~=") {
                // `~=3.13.2` stays in 3.13, `~=3.13` goes on to any 3
                let (major, minor, parts) = parse(version)?;
                (parts >= 3).then_some((major, minor))
            } else {
                None
            }
        })
        .min()
}

/// the python the project's own virtual environment was made from. one that's merely
/// active may be anyone's, so it isn't asked
fn venv_python(root: &Path, config: &Config) -> Option<(u8, u8)> {
    let configured = config.venv.as_ref().map(|venv| root.join(venv));
    let candidates = [
        configured,
        Some(root.join(".venv")),
        Some(root.join("venv")),
    ];

    candidates.into_iter().flatten().find_map(|venv| {
        let config = std::fs::read_to_string(venv.join("pyvenv.cfg")).ok()?;
        let version = setting(&config, "version").or_else(|| setting(&config, "version_info"))?;
        let mut parts = version.split('.');

        Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
    })
}

/// a `key = value` line of a pyvenv.cfg
fn setting(config: &str, key: &str) -> Option<String> {
    config
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim().to_string())
}

/// the nearest directory at or above `start` that looks like a project's root
pub fn find_root(start: &Path) -> PathBuf {
    let start = start.canonicalize().unwrap_or_else(|_| start.into());
    let start = if start.is_file() {
        start.parent().unwrap_or(&start).to_path_buf()
    } else {
        start
    };

    let markers = ["raiseattention.toml", "pyproject.toml", ".git"];
    let root = start
        .ancestors()
        .find(|directory| markers.iter().any(|marker| directory.join(marker).exists()));

    root.unwrap_or(&start).into()
}

/// where tests live
const TESTS: &[&str] = &[
    "tests/**",
    "test/**",
    "**/tests/**",
    "**/test/**",
    "**/test_*.py",
    "**/*_test.py",
    "**/conftest.py",
];

/// how far from the project's own code we'll read installed source
const MAX_DEPTH: u8 = 6;

/// a line of a .pyras file that was left out, or a knowledge glob that matches nothing, and why
#[derive(Clone, Debug)]
pub struct Unlearnt {
    pub path: PathBuf,
    pub line: usize,
    pub message: String,
    /// a glob that matches nothing, not a line
    pub glob: bool,
}

pub struct World {
    pub root: PathBuf,
    pub config: Config,
    pub know: Knowledge,
    /// lines of the installed packages' and the project's .pyras files that were left out,
    /// and the project's knowledge globs that match nothing
    pub unlearnt: Vec<Unlearnt>,
    pub modules: Vec<Rc<Module>>,
    /// how many of the modules are the project's own. they come first
    pub own: usize,
    /// dotted name to module, with None for a name that was looked for and not found
    names: HashMap<String, Option<u32>>,
    site: Vec<PathBuf>,
    overrides: Vec<(GlobSet, Level)>,
    /// handed back to whoever opens the next world
    pub cache: Cache,
}

/// skeletons of files already read, by path, so an editor's every keystroke doesn't re-read the world
pub type Cache = HashMap<PathBuf, (u64, Rc<Module>)>;

impl World {
    /// read the project at `root`, with `open` standing in for files an editor hasn't saved
    pub fn open(
        root: &Path,
        config: Config,
        open: &HashMap<PathBuf, String>,
        cache: Cache,
    ) -> Result<World, String> {
        // what's known, later winning: bundled, then a package's own raises.pyras, then a
        // `-raises` folder written for it, then the project's files, then its configuration
        let site = site_packages(root, &config);
        let mut know = Knowledge::bundled();
        let mut unlearnt = Vec::new();
        if config.external {
            for (path, package) in installed_knowledge(&site) {
                learn(&mut know, &path, Some(&package), &mut unlearnt);
            }
        }

        let mut overrides = Vec::new();
        for entry in &config.overrides {
            overrides.push((globs(&entry.paths)?, entry.level));
        }
        let knowledge = globs(&config.knowledge)?;
        let mut matched = vec![false; config.knowledge.len()];

        let mut world = World {
            root: root.into(),
            site,
            know,
            unlearnt,
            modules: Vec::new(),
            own: 0,
            names: HashMap::new(),
            overrides,
            config,
            cache,
        };

        let mut exclude = world.config.exclude.clone();
        if !world.config.tests {
            exclude.extend(TESTS.iter().map(|glob| glob.to_string()));
        }
        let exclude = globs(&exclude)?;
        let mut paths = Vec::new();
        let mut known = Vec::new();

        for entry in ignore::WalkBuilder::new(root).build().flatten() {
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap_or(path);

            if path.extension().is_some_and(|extension| extension == "py")
                && !exclude.is_match(relative)
            {
                paths.push(path.to_path_buf());
            } else if path.is_file() && knowledge.is_match(relative) {
                known.push(path.to_path_buf());
                for index in knowledge.matches(relative) {
                    matched[index] = true;
                }
            }
        }
        paths.sort();
        known.sort();

        // a glob that matches nothing is knowledge that isn't being read
        for (pattern, _) in world
            .config
            .knowledge
            .iter()
            .zip(&matched)
            .filter(|(_, matched)| !**matched)
        {
            let (path, line) = configured_at(root, pattern);
            world.unlearnt.push(Unlearnt {
                path,
                line,
                message: format!("`{pattern}` in knowledge matches no file"),
                glob: true,
            });
        }

        for path in known {
            learn(&mut world.know, &path, None, &mut world.unlearnt);
        }
        for (name, raises) in &world.config.raises {
            world.know.know(
                name,
                parse_raises(raises).map_err(|error| format!("raises: \"{name}\": {error}"))?,
            );
        }
        world.know.allow.extend(world.config.allow.iter().cloned());

        for path in paths {
            let source = match open.get(&path) {
                Some(text) => text.clone(),
                None => match std::fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(_) => continue,
                },
            };

            let (name, alias) = module_names(root, &path);
            let module = cached(&mut world.cache, &path, source, |source| {
                extract(&name, &path, source, false, 0)
            });
            let index = world.modules.len() as u32;

            world.modules.push(module);
            world.names.entry(name).or_insert(Some(index));
            if let Some(alias) = alias {
                world.names.entry(alias).or_insert(Some(index));
            }
        }
        world.own = world.modules.len();

        Ok(world)
    }

    /// the module with this dotted name, read from the installed packages if it has to be
    pub fn module(&mut self, name: &str, from_depth: u8) -> Option<u32> {
        if let Some(found) = self.names.get(name) {
            return *found;
        }

        let found = if !self.config.external || from_depth >= MAX_DEPTH {
            None
        } else {
            self.installed(name).and_then(|path| {
                let source = std::fs::read_to_string(&path).ok()?;
                let module = cached(&mut self.cache, &path, source, |source| {
                    extract(name, &path, source, true, from_depth + 1)
                });

                self.modules.push(module);
                Some(self.modules.len() as u32 - 1)
            })
        };

        self.names.insert(name.into(), found);
        found
    }

    /// where an installed module's source is, if it has any
    fn installed(&self, name: &str) -> Option<PathBuf> {
        let relative = name.replace('.', "/");

        self.site.iter().find_map(|site| {
            let file = site.join(format!("{relative}.py"));
            let package = site.join(&relative).join("__init__.py");

            if file.is_file() {
                Some(file)
            } else if package.is_file() {
                Some(package)
            } else {
                None
            }
        })
    }

    /// how much the file a module came from wants to hear
    pub fn level(&self, module: &Module) -> Level {
        if let Some(level) = module.level {
            return level;
        }

        let relative = module.path.strip_prefix(&self.root).unwrap_or(&module.path);
        let overridden = self
            .overrides
            .iter()
            .rev()
            .find(|(paths, _)| paths.is_match(relative));

        overridden.map_or(self.config.level, |(_, level)| *level)
    }
}

fn globs(patterns: &[String]) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(Glob::new(pattern).map_err(|error| error.to_string())?);
    }

    builder.build().map_err(|error| error.to_string())
}

/// a module's skeleton, from the cache if its source hasn't changed
fn cached(
    cache: &mut Cache,
    path: &Path,
    source: String,
    extract: impl FnOnce(String) -> Module,
) -> Rc<Module> {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    let hash = hasher.finish();

    if let Some((cached, module)) = cache.get(path)
        && *cached == hash
    {
        return module.clone();
    }

    let module = Rc::new(extract(source));
    cache.insert(path.into(), (hash, module.clone()));
    module
}

/// a file's dotted module name, and a second one if its path from the root reads differently
///
/// the name comes from the packages the file sits in: every directory up with an
/// `__init__.py`. a file in no package is named by its path from the root, less a leading `src`
fn module_names(root: &Path, path: &Path) -> (String, Option<String>) {
    let dotted = |base: &Path| {
        let relative = path.strip_prefix(base).unwrap_or(path).with_extension("");
        let mut parts: Vec<String> = relative
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect();

        if parts.last().is_some_and(|last| last == "__init__") {
            parts.pop();
        }
        parts.join(".")
    };

    let mut top = path.parent().unwrap_or(root);
    while top.join("__init__.py").is_file() && top != root {
        top = top.parent().unwrap_or(root);
    }

    let source = root.join("src");
    let by_path = dotted(if path.starts_with(&source) {
        &source
    } else {
        root
    });

    if top == path.parent().unwrap_or(root) {
        (by_path, None)
    } else {
        let by_package = dotted(top);
        let alias = (by_path != by_package).then_some(by_path);

        (by_package, alias)
    }
}

/// the file the configuration is in, and the line a setting's value is on, or the first
fn configured_at(root: &Path, value: &str) -> (PathBuf, usize) {
    let own = root.join("raiseattention.toml");
    let path = match own.is_file() {
        true => own,
        false => root.join("pyproject.toml"),
    };

    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let line = text
        .lines()
        .position(|line| {
            line.contains(&format!("\"{value}\"")) || line.contains(&format!("'{value}'"))
        })
        .map_or(1, |index| index + 1);

    (path, line)
}

/// read a .pyras file over what's known, noting the lines left out
fn learn(know: &mut Knowledge, path: &Path, package: Option<&str>, unlearnt: &mut Vec<Unlearnt>) {
    let left = match std::fs::read_to_string(path) {
        Ok(text) => know.load(&text, package),
        Err(error) => vec![(1, error.to_string())],
    };

    unlearnt.extend(left.into_iter().map(|(line, message)| Unlearnt {
        path: path.into(),
        line,
        message,
        glob: false,
    }));
}

/// the .pyras files installed packages bring, in the order they're read, each with the
/// package it may speak for: every `<package>/raises.pyras`, then every
/// `<package>-raises/*.pyras`. one written for a package beats its own, as a `-stubs`
/// package beats inline types: whoever installed it did so on purpose
fn installed_knowledge(site: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut own = Vec::new();
    let mut written_for = Vec::new();

    // the standard library's directory is in `site` too, and has no packages' knowledge
    for directory in site.iter().filter(|site| site.ends_with("site-packages")) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        folders.retain(|folder| folder.is_dir());
        folders.sort();

        for folder in folders {
            let name = folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();

            if let Some(package) = name.strip_suffix("-raises") {
                let Ok(entries) = std::fs::read_dir(&folder) else {
                    continue;
                };
                let mut files: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
                files.retain(|file| {
                    file.extension()
                        .is_some_and(|extension| extension == "pyras")
                });
                files.sort();

                written_for.extend(files.into_iter().map(|file| (file, package.to_string())));
            } else if folder.join("raises.pyras").is_file() {
                own.push((folder.join("raises.pyras"), name));
            }
        }
    }

    own.extend(written_for);
    own
}

/// where installed source is: the virtual environment's site-packages, then its python's standard library
fn site_packages(root: &Path, config: &Config) -> Vec<PathBuf> {
    let configured = config.venv.as_ref().map(|venv| root.join(venv));
    let active = std::env::var_os("VIRTUAL_ENV").map(PathBuf::from);
    let candidates = [
        configured,
        Some(root.join(".venv")),
        Some(root.join("venv")),
        active,
    ];

    for venv in candidates.into_iter().flatten() {
        let mut found = vec![venv.join("Lib/site-packages")];

        if let Ok(entries) = std::fs::read_dir(venv.join("lib")) {
            found.extend(
                entries
                    .flatten()
                    .map(|entry| entry.path().join("site-packages")),
            );
        }

        found.retain(|directory| directory.is_dir());
        if !found.is_empty() {
            found.sort();
            found.extend(standard_library(&venv));
            return found;
        }
    }

    Vec::new()
}

/// the standard library of the python a virtual environment was made from
///
/// pyvenv.cfg has `home`, the directory of that python's executable
fn standard_library(venv: &Path) -> Vec<PathBuf> {
    let Ok(config) = std::fs::read_to_string(venv.join("pyvenv.cfg")) else {
        return Vec::new();
    };

    let (Some(home), Some(version)) = (
        setting(&config, "home"),
        setting(&config, "version").or_else(|| setting(&config, "version_info")),
    ) else {
        return Vec::new();
    };

    let minor: Vec<&str> = version.split('.').take(2).collect();
    let home = PathBuf::from(home);
    let places = [
        home.join(format!("../lib/python{}", minor.join("."))),
        home.join("Lib"),
    ];

    places
        .into_iter()
        .filter(|place| place.join("os.py").is_file())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_python_is_the_lowest_bound() {
        assert_eq!(oldest_python(">=3.10"), Some((3, 10)));
        assert_eq!(oldest_python(">=3.9, <4"), Some((3, 9)));
        assert_eq!(oldest_python("~=3.11.2"), Some((3, 11)));
        assert_eq!(oldest_python("==3.12.*"), Some((3, 12)));
        assert_eq!(oldest_python("<3.14"), None);
        assert_eq!(oldest_python(">=3"), None);

        assert_eq!(newest_python(">=3.13"), None);
        assert_eq!(newest_python(">=3.13,<3.14"), Some((3, 13)));
        assert_eq!(newest_python(">=3.11, <=3.13"), Some((3, 13)));
        assert_eq!(newest_python("==3.12.*"), Some((3, 12)));
        assert_eq!(newest_python("~=3.13.2"), Some((3, 13)));
        assert_eq!(newest_python("~=3.13"), None);
        assert_eq!(newest_python(">=3.9, <4"), None);
        assert_eq!(newest_python("<3.14.2"), Some((3, 14)));
    }

    #[test]
    fn python_is_a_version_in_text() {
        let config: Config = toml::from_str("python = \"3.10\"").unwrap();
        assert_eq!(config.python, Some((3, 10)));
        assert!(toml::from_str::<Config>("python = 3.10").is_err());
        assert!(toml::from_str::<Config>("python = \"3\"").is_err());
        assert_eq!(toml::from_str::<Config>("").unwrap().python, None);
    }

    #[test]
    fn names_come_from_packages_or_paths() {
        let root =
            std::env::temp_dir().join(format!("raiseattention-names-{}", std::process::id()));
        let package = root.join("src/package/inner");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(root.join("src/package/__init__.py"), "").unwrap();
        std::fs::write(package.join("__init__.py"), "").unwrap();

        assert_eq!(
            module_names(&root, &package.join("module.py")).0,
            "package.inner.module"
        );
        assert_eq!(
            module_names(&root, &package.join("__init__.py")).0,
            "package.inner"
        );
        assert_eq!(
            module_names(&root, &root.join("scripts/tool.py")),
            ("scripts.tool".into(), None)
        );
        assert_eq!(module_names(&root, &root.join("src/loose.py")).0, "loose");

        std::fs::remove_dir_all(&root).unwrap();
    }
}
