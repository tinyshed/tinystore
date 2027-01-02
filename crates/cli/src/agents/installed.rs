//! The TinyStore packages a project has installed, and where each keeps its
//! skill. It reads files and runs nothing: `cargo metadata` and `go list` may
//! write a lock file or reach the network.
//!
//! | Language   | Found by                                            | The skill, inside the package              |
//! |------------|-----------------------------------------------------|--------------------------------------------|
//! | TypeScript | `node_modules`                                      | `skills/tinystore/SKILL.md`                |
//! | Python     | `.venv`, `venv`, `VIRTUAL_ENV`, `CONDA_PREFIX`      | `.agents/skills/tinystore/SKILL.md`        |
//! | Go         | `go.mod`, then the module cache                     | `skills/tinystore/SKILL.md`                |
//! | Rust       | a path in `Cargo.toml`, `Cargo.lock`, the registry  | `skills/tinystore/SKILL.md`                |

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::asked::{Refused, failed};

const SKILL: &str = "skills/tinystore/SKILL.md";
const GO_MODULE: &str = "tinyshed.org/tinystore";

/// An installed package's skill, its path as any machine with the project
/// may read it: from the project, or from the user's home.
#[derive(Debug)]
pub(super) struct Skill {
    pub(super) language: &'static str,
    pub(super) path: String,
}

/// The skill of every TinyStore package `project` has installed, one a language.
pub(super) fn skills(project: &Path) -> Result<Vec<Skill>, Refused> {
    let places = Places::of(project)?;
    let packages = [
        ("TypeScript", places.npm(), SKILL.to_owned()),
        ("Python", places.python(), format!(".agents/{SKILL}")),
        ("Go", places.go(), SKILL.to_owned()),
        ("Rust", places.rust(), SKILL.to_owned()),
    ];
    let mut found = Vec::new();
    let mut without = Vec::new();
    for (language, package, skill) in packages {
        let Some(package) = package else { continue };
        let path = package.join(skill);
        if path.is_file() {
            found.push(Skill { language, path: places.shown(&path) });
        } else {
            without.push(places.shown(&package));
        }
    }
    if !found.is_empty() {
        return Ok(found);
    }
    Err(failed(match &without[..] {
        [] => format!(
            "{}: no TinyStore package is installed here: node_modules, a Python environment, go.mod and Cargo.lock \
             name none",
            project.display()
        ),
        old => format!("{}: this version of the package carries no skill yet: upgrade it", old.join(", ")),
    }))
}

/// Where a project's packages may lie.
struct Places {
    /// The project's directory and those above it, up to its repository's.
    above: Vec<PathBuf>,
    home: Option<PathBuf>,
}

impl Places {
    fn of(project: &Path) -> Result<Places, Refused> {
        let project = project.canonicalize().map_err(|error| failed(format!("{}: {error}", project.display())))?;
        let home = env::home_dir().map(whole);
        let mut above = Vec::new();
        for dir in project.ancestors() {
            // without a repository, a home's own node_modules is another's
            if !above.is_empty() && (home.as_deref() == Some(dir) || dir.parent().is_none()) {
                break;
            }
            above.push(dir.to_owned());
            if dir.join(".git").exists() {
                break;
            }
        }
        Ok(Places { above, home })
    }

    fn npm(&self) -> Option<PathBuf> {
        self.nearest(|dir| existing(dir.join("node_modules/@tinyshed/tinystore")))
    }

    fn python(&self) -> Option<PathBuf> {
        let active = || ["VIRTUAL_ENV", "CONDA_PREFIX"].into_iter().filter_map(given).find_map(|dir| in_python(&dir));
        self.nearest(|dir| [".venv", "venv"].iter().find_map(|name| in_python(&dir.join(name)))).or_else(active)
    }

    fn go(&self) -> Option<PathBuf> {
        let (dir, text) = self.nearest(|dir| Some((dir.to_owned(), fs::read_to_string(dir.join("go.mod")).ok()?)))?;
        match go_module(&text)? {
            GoModule::At(path) => existing(dir.join(path)),
            GoModule::Cached(module) => {
                let path = given("GOPATH").and_then(|paths| env::split_paths(&paths).next());
                let path = path.or_else(|| Some(self.home.as_ref()?.join("go")));
                let cache = given("GOMODCACHE").or_else(|| Some(path?.join("pkg/mod")))?;
                existing(whole(cache).join(module))
            }
        }
    }

    fn rust(&self) -> Option<PathBuf> {
        self.nearest(crate_at_a_path).or_else(|| self.crate_of_the_registry())
    }

    fn crate_of_the_registry(&self) -> Option<PathBuf> {
        let version = self.nearest(locked_version)?;
        let cargo = given("CARGO_HOME").or_else(|| Some(self.home.as_ref()?.join(".cargo")))?;
        // a directory an index: crates.io's, or a mirror's
        let indexes = fs::read_dir(whole(cargo).join("registry/src")).ok()?;
        indexes.flatten().find_map(|index| existing(index.path().join(format!("tinystore-{version}"))))
    }

    /// What `look` finds in the project's directory, or in the nearest above it.
    fn nearest<T>(&self, look: impl Fn(&Path) -> Option<T>) -> Option<T> {
        self.above.iter().find_map(|dir| look(dir))
    }

    /// `path` from the project's directory, or from the home as `~/`, so that
    /// an `AGENTS.md` in a repository says the same on every machine.
    fn shown(&self, path: &Path) -> String {
        let from_project = self.above.iter().enumerate().find_map(|(up, dir)| {
            let rest = path.strip_prefix(dir).ok()?;
            Some(format!("{}{}", "../".repeat(up), rest.display()))
        });
        let from_home = || Some(format!("~/{}", path.strip_prefix(self.home.as_ref()?).ok()?.display()));
        let shown = from_project.or_else(from_home).unwrap_or_else(|| path.display().to_string());
        // canonicalize's spelling of a Windows path, which few programs read
        let shown = shown.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(shown);
        if cfg!(windows) { shown.replace('\\', "/") } else { shown }
    }
}

/// The directory as `canonicalize` spells it, so that one is found inside
/// another however each was given.
fn whole(dir: PathBuf) -> PathBuf {
    dir.canonicalize().unwrap_or(dir)
}

fn given(variable: &str) -> Option<PathBuf> {
    env::var_os(variable).filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn existing(dir: PathBuf) -> Option<PathBuf> {
    dir.is_dir().then_some(dir)
}

/// The package in a Python environment: `Lib/site-packages` on Windows,
/// `lib/python3.13/site-packages` elsewhere.
fn in_python(environment: &Path) -> Option<PathBuf> {
    let environment = whole(environment.to_owned());
    let in_packages = |lib: PathBuf| existing(lib.join("site-packages/tinystore"));
    in_packages(environment.join("Lib")).or_else(|| {
        let versions = fs::read_dir(environment.join("lib")).ok()?;
        versions.flatten().find_map(|version| in_packages(version.path()))
    })
}

/// Where a `go.mod` takes the module from.
#[derive(Debug, PartialEq)]
enum GoModule {
    /// A directory a `replace` names, from the `go.mod`'s own.
    At(String),
    /// The module cache's name of it, `tinyshed.org/tinystore@v0.16.0`.
    Cached(String),
}

/// The module a `go.mod` requires, or what its `replace` puts in its place.
fn go_module(text: &str) -> Option<GoModule> {
    let mut required = None;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or_default();
        let words: Vec<&str> =
            line.split_whitespace().skip_while(|word| matches!(*word, "require" | "replace")).collect();
        if words.first() != Some(&GO_MODULE) {
            continue;
        }
        let replaced = words.iter().position(|word| *word == "=>").map(|at| &words[at + 1..]);
        match (replaced, &words[1..]) {
            (Some([module, version]), _) => return Some(GoModule::Cached(format!("{module}@{version}"))),
            (Some([path]), _) => return Some(GoModule::At((*path).to_owned())),
            (None, [version, ..]) => required = Some(GoModule::Cached(format!("{GO_MODULE}@{version}"))),
            _ => {}
        }
    }
    required
}

/// The crate where `Cargo.toml` names it by a path, a workspace's among them.
fn crate_at_a_path(dir: &Path) -> Option<PathBuf> {
    let manifest: toml::Table = fs::read_to_string(dir.join("Cargo.toml")).ok()?.parse().ok()?;
    let workspace = manifest.get("workspace").and_then(toml::Value::as_table);
    let tables = [Some(&manifest), workspace].into_iter().flatten();
    let path = tables.filter_map(|table| table.get("dependencies")?.get("tinystore")?.get("path")?.as_str()).next()?;
    existing(whole(dir.join(path)))
}

/// The version `Cargo.lock` has of the crate.
fn locked_version(dir: &Path) -> Option<String> {
    let lock: toml::Table = fs::read_to_string(dir.join("Cargo.lock")).ok()?.parse().ok()?;
    let packages = lock.get("package")?.as_array()?;
    let named = |package: &&toml::Value| package.get("name").and_then(toml::Value::as_str) == Some("tinystore");
    Some(packages.iter().find(named)?.get("version")?.as_str()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_go_mod_says_where_the_module_is() {
        let cached = |module: &str| Some(GoModule::Cached(module.to_owned()));
        let required = "module app\n\nrequire (\n\ttinyshed.org/tinystore v0.16.0 // indirect\n)\n";
        assert_eq!(go_module(required), cached("tinyshed.org/tinystore@v0.16.0"));
        let one_line = "require tinyshed.org/tinystore v0.16.0\n";
        assert_eq!(go_module(one_line), cached("tinyshed.org/tinystore@v0.16.0"));
        let local = format!("{one_line}replace tinyshed.org/tinystore => ../tinystore/sdk/go\n");
        assert_eq!(go_module(&local), Some(GoModule::At("../tinystore/sdk/go".to_owned())));
        let fork = format!("replace tinyshed.org/tinystore v0.16.0 => example.com/fork v1.2.3\n{one_line}");
        assert_eq!(go_module(&fork), cached("example.com/fork@v1.2.3"));
        assert_eq!(go_module("module tinyshed.org/other\n"), None);
    }
}
