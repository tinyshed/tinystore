//! `tinystore agents` as a person runs it in a project: the skill of each
//! language's package found where its installer puts it, and `AGENTS.md`
//! changed between its markers alone.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");

/// A project's repository, and the home its installers keep packages in.
struct Machine {
    dir: tempfile::TempDir,
}

impl Machine {
    fn new() -> Machine {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("app/.git")).unwrap();
        fs::create_dir(dir.path().join("home")).unwrap();
        Machine { dir }
    }

    fn app(&self) -> PathBuf {
        self.dir.path().join("app")
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn agents(&self, at: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        let home = self.dir.path().join("home");
        let mut command = Command::new(BINARY);
        command.arg("agents").args(args).current_dir(at).env("HOME", &home).env("USERPROFILE", &home);
        for variable in ["VIRTUAL_ENV", "CONDA_PREFIX", "GOPATH", "GOMODCACHE", "CARGO_HOME"] {
            command.env_remove(variable);
        }
        let ran = command.output().unwrap();
        (ran.status.code(), String::from_utf8(ran.stdout).unwrap(), String::from_utf8(ran.stderr).unwrap())
    }

    fn written(&self) -> String {
        fs::read_to_string(self.app().join("AGENTS.md")).unwrap()
    }
}

const NPM: &str = "node_modules/@tinyshed/tinystore/skills/tinystore/SKILL.md";

// contract: CLI-21
#[test]
fn the_lines_are_written_once_and_what_is_around_them_stays() {
    let machine = Machine::new();
    let app = machine.app();
    machine.write(&format!("app/{NPM}"), "a skill");
    machine.write("app/AGENTS.md", "# Our rules\n\nTabs.");

    let (code, _, told) = machine.agents(&app, &["--check"]);
    assert!(code == Some(1) && told.contains("is out of date: run `tinystore agents`"), "{told}");
    assert_eq!(machine.written(), "# Our rules\n\nTabs.", "a check writes nothing");

    let (code, said, told) = machine.agents(&app, &[]);
    assert_eq!(code, Some(0), "{told}");
    assert!(said.contains("wrote where the skill is") && said.contains(NPM), "{said}");
    let once = machine.written();
    assert!(once.starts_with("# Our rules\n\nTabs.\n\n<!-- tinystore agents:"), "{once}");
    assert!(once.contains(&format!("- TypeScript: `{NPM}`\n<!-- /tinystore agents -->\n")), "{once}");

    let (code, said, _) = machine.agents(&app, &[]);
    assert!(code == Some(0) && said.contains("up to date"), "{said}");
    assert_eq!(machine.agents(&app, &["--check"]).0, Some(0));
    assert_eq!(machine.written(), once);

    fs::write(app.join("AGENTS.md"), once.replace("TypeScript", "Old") + "\nAfter.\n").unwrap();
    assert_eq!(machine.agents(&app, &[]).0, Some(0));
    assert_eq!(machine.written(), once.clone() + "\nAfter.\n");

    let torn = once.replace("<!-- /tinystore agents -->", "");
    fs::write(app.join("AGENTS.md"), &torn).unwrap();
    let (code, _, told) = machine.agents(&app, &[]);
    assert!(code == Some(1) && told.contains("do not pair"), "{told}");
    assert_eq!(machine.written(), torn);
}

// contract: CLI-21
#[test]
fn each_languages_package_is_found_where_it_is_installed() {
    let machine = Machine::new();
    machine.write(&format!("app/{NPM}"), "a skill");
    let python = if cfg!(windows) { ".venv/Lib/site-packages" } else { ".venv/lib/python3.13/site-packages" };
    let python = format!("{python}/tinystore/.agents/skills/tinystore/SKILL.md");
    machine.write(&format!("app/{python}"), "a skill");
    machine.write("app/go.mod", "module app\n\nrequire tinyshed.org/tinystore v0.16.0\n");
    let go = "go/pkg/mod/tinyshed.org/tinystore@v0.16.0/skills/tinystore/SKILL.md";
    machine.write(&format!("home/{go}"), "a skill");
    machine.write("app/Cargo.lock", "version = 4\n\n[[package]]\nname = \"tinystore\"\nversion = \"0.16.0\"\n");
    let rust = ".cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tinystore-0.16.0/skills/tinystore/SKILL.md";
    machine.write(&format!("home/{rust}"), "a skill");

    // a package of a repository, its installs at the root
    fs::create_dir_all(machine.app().join("packages/api")).unwrap();
    let (code, _, told) = machine.agents(&machine.app(), &["packages/api"]);
    assert_eq!(code, Some(0), "{told}");
    let written = fs::read_to_string(machine.app().join("packages/api/AGENTS.md")).unwrap();
    let lines: Vec<&str> = written.lines().filter(|line| line.starts_with("- ")).collect();
    let expected = [
        format!("- TypeScript: `../../{NPM}`"),
        format!("- Python: `../../{python}`"),
        format!("- Go: `~/{go}`"),
        format!("- Rust: `~/{rust}`"),
    ];
    assert_eq!(lines, expected);
    assert!(!machine.app().join("AGENTS.md").exists(), "only the project it was given");
}

#[test]
fn a_crate_named_by_a_path_is_read_where_it_is() {
    let machine = Machine::new();
    machine.write("app/Cargo.toml", "[workspace.dependencies]\ntinystore = { path = \"vendor/tinystore\" }\n");
    machine.write("app/vendor/tinystore/skills/tinystore/SKILL.md", "a skill");
    let (code, said, told) = machine.agents(&machine.app(), &[]);
    assert_eq!(code, Some(0), "{told}");
    assert!(said.contains("Rust        vendor/tinystore/skills/tinystore/SKILL.md"), "{said}");
}

#[test]
fn a_project_without_the_package_is_told_and_gets_no_file() {
    let machine = Machine::new();
    let app = machine.app();
    let (code, _, told) = machine.agents(&app, &[]);
    assert!(code == Some(1) && told.contains("no TinyStore package is installed here"), "{told}");
    machine.write("app/node_modules/@tinyshed/tinystore/package.json", "{}");
    let (code, _, told) = machine.agents(&app, &[]);
    assert!(code == Some(1) && told.contains("carries no skill yet: upgrade it"), "{told}");
    assert!(!app.join("AGENTS.md").exists());
    let (code, _, told) = machine.agents(&app, &["nowhere"]);
    assert!(code == Some(1) && told.contains("nowhere: no such directory"), "{told}");
    assert_eq!(machine.agents(&app, &["a", "b"]).0, Some(2));
}
