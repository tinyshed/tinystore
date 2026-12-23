# Packages and First-Party Libraries

One `package.blood` per package; `workspace.blood` groups members. `blood show` and `blood map` cover `std`, every workspace member and the packages you've added.

## Manifest (`package.blood`)

```blood
Package {
    name: "app"
    entry: "app.main" // `blood run` starts this
    deps: [
        Dep { name: "regex", source: .Blood }
        Dep { name: "http", source: .Blood, caps: [.Clock, .Fs, .Net, .Process, .Random, .Scheduler] }
    ]
    test_deps: [Dep { name: "verify", source: .Blood }]
    grants: [
        Grant { via: ["http", "schedule"], caps: [.Clock] }
        Grant { via: ["http", "tls"], caps: [.Fs] }
        Grant { via: ["http", "tls.io"], caps: [.Fs, .Net] }
    ]
}
```

Only `name` is required: up to 128 ASCII letters, digits, `_`, `-` and `.`, such as `app` or `ui.app`. Each part between dots starts with a letter or `_`.

- **Sources:** `.Blood` is one of Blood's own packages, fetched at your compiler's `vX.Y.Z` release tag. `.Path { path: "../shared" }` is a workspace member's folder, relative to this one; with no `source`, the member is found by name. `.Git { url, tag | branch | rev, path? }` is a repository (`path` picks a subfolder). `package.lock` pins the exact contents.
- **Capabilities:** leave `caps` out and the package may use whatever its `needs` add up to. Set it to allow only some of `.Fs .Net .Process .Env .Stdio .Tty .Clock .Random .Db .Scheduler`; `[]` allows none. Tests here also get `test_caps`. For a workspace dependency, your `caps` and its `Dep.caps` must both cover what it declares and passes on (in `test_deps`, your `test_caps` count too).
- **External packages get nothing by default.** A direct dependency gets what its `Dep { caps }` lists. A package you don't depend on directly needs a `Grant` if it asks for access, and `via` starts at the package you added. `blood pkg add http` prints these lines, ready to paste (`--caps` covers only the `Dep`). Then run `blood pkg lock`. A package in your `deps` can't also have a `Grant`.
- **`grants`** go in `workspace.blood`, or in `package.blood` if there's no workspace. Those in a fetched package don't count, and its `test_deps` aren't fetched.
- **C code** needs `ffi`, `allow_ffi` or `allow_callbacks`: see `blood guide ffi`.
- **Other fields:** `trust`, `version`, `src`, `batches`, `unloaded`, and `toolchain` if there's no workspace. A name can't be in both `deps` and `test_deps`.

## Workspace and tests

```blood
Workspace { members: ["app", "pkg/*"] }
```

`members` is required (`pkg/*` is one level, `pkg/**` all of them). The optional fields are `grants`, `toolchain` (see Compiler version below) and `default`, a list of members that has no effect yet. A command covers every member unless you name what to check or test. Start with `blood new [PATH]` (`--lib`, `--workspace`), then `blood check && blood test && blood build app.main -o ./demo` (Clang 16+).

Put tests in a sibling `foo_tests.blood` (`*_spec.blood`, `tests.blood` and inline `test` also work). Without `batches`, test files go in their own batch that builds skip. With it, say so yourself: `Batch { name: "tests", marks: [.Test, .Leaf], include: [...], exclude: [...] }`. The first batch that matches a file claims it. In a workspace, these paths start at its root (`pkg/app/*.blood`), otherwise at the package. Here `*` matches in subfolders too, and a folder's name covers everything in it.

## `blood pkg`

```sh
blood pkg add csv                      # one of Blood's own packages
blood pkg add github:owner/repo@v1.0.0 # a Git tag or 40-hex SHA
blood pkg add ../local-lib             # a workspace member
blood pkg remove NAME [--test] [--dry-run]
blood pkg update [NAME] [--dry-run] [--offline]
blood pkg lock [--offline]
blood pkg fetch [--offline]
blood pkg why NAME
blood pkg info NAME
```

`add` also takes `--name`, `--test`, `--path`, `--hash`, `--caps`, `--allow-ffi`, `--allow-callback IDENT`, `--dry-run` and `--offline`; a Git URL takes one of `--tag`, `--branch` or `--rev`.

`.Blood` uses the release tag, so `csv@ref`, `--tag`, `--branch` and `--rev` are refused. Between releases a source build can keep the last version number while `std` changes. To match that build, use its full lowercase commit SHA for each direct dependency: change `http`'s `source` to `.Git { url: "https://github.com/anomalyco/blood.git", rev: "SHA", path: "pkg/http" }`, keep `caps` and `grants`, then run `blood pkg lock`. Workspace siblings follow that commit.

**Publishing:** there's no central registry. Run `blood new mylib --lib`, push it to Git and tag it (`git tag v0.1.0 && git push --tags`). Others add `github:owner/mylib@v0.1.0`, with `--path` for a folder in a bigger repository.

## Compiler version

`toolchain: "X.Y.Z"` pins the compiler (no `v`; if the pin is too old, the error names the oldest version allowed). It goes in `workspace.blood`, or in `package.blood` if there's no workspace. `blood` looks for it in the folder you're in and the ones above, switches to that version before it loads the project, and downloads it if you don't have it.

```sh
blood toolchain use X.Y.Z      # write the pin
blood toolchain install X.Y.Z  # download a version
blood toolchain default X.Y.Z  # point ~/.blood/bin/blood at an installed version
blood toolchain list           # * marks the version you're running
```

`BLOOD_TOOLCHAIN=X.Y.Z` overrides the pin, and `BLOOD_TOOLCHAIN=local` ignores it. With `BLOOD_TOOLCHAIN_AUTO=0` or `BLOOD_OFFLINE=1`, a missing version is an error instead of an automatic download. Downloads and `default` don't work on Windows yet: [install each version yourself](../releasing.md#use-a-release-in-another-repository).

Blood's own packages lock to `refs/tags/vX.Y.Z`, so run `blood pkg update` after changing `X.Y.Z`.

## Environment variables

- `BLOOD_TOOLCHAIN_REPO=owner/repo`: the GitHub repository for compilers and Blood's own packages, normally `anomalyco/blood`. If it's unset, compiler downloads try `BLOOD_RELEASE_REPO`.
- `BLOOD_PKG_OFFICIAL_REPO`: changes the official repository URL, keeping the release tag for `.Blood`. Use `https://` or a clone's full path.
- `BLOOD_PKG_CACHE`: where fetched packages are kept, normally `~/.cache/blood/pkgs` (`%LOCALAPPDATA%\blood\pkgs` on Windows).
- `BLOOD_PKG_ALLOW_LOCAL=1`: for testing, lets packages you fetch depend on local `file://` repositories. Your own `deps` never need it.
- `BLOOD_STD_STORE`: the precompiled standard library, normally the `std-store` folder beside `blood`. `0` turns it off. A path is ignored when `blood` switches to another version.

Keep these set for `blood check`, `test` and `build` too, not only for `blood pkg`. For a private GitHub repository, run `gh auth login` for compilers, and set up Git credentials for packages, for example with `gh auth setup-git`.

See also: `blood guide std`, `blood guide language`, `blood guide ui`. This list is [`pkg/README.md`](../../pkg/README.md):

<!-- include: pkg/README.md -->
