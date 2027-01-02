"""Print a Python SDK engine's public API as JSON for the site's API pages.

    python reference/python.py <package dir> <module>...

Reads the source with ast and imports nothing, so the SDK's dependencies need
not be installed. A name is public when the package's __all__ exports it or
the Store class keeps an instance of it, as store.kv keeps a Kv. Each item has
the shape web/reference/go prints: its code without bodies, its docstring as
markdown, and its members, those a class of the package gives it among them.
"""

from __future__ import annotations

import ast
import copy
import json
import re
import sys
from pathlib import Path


def main() -> None:
    package, modules = Path(sys.argv[1]), sys.argv[2:]
    public = exported(package) | kept_by_store(package)
    whole = exported_whole(package)
    items = []
    trees = {module: ast.parse((package / f"{module}.py").read_text(encoding="utf-8")) for module in modules}
    public |= unpacked(trees, public)
    for tree in trees.values():
        read_fields(tree)
    classes = Classes(package, public)
    for module, tree in trees.items():
        if module in whole:
            items.append(constants(module, tree))
            continue
        for at, node in enumerate(tree.body):
            if named(node) in public:
                following = tree.body[at + 1] if at + 1 < len(tree.body) else None
                items.append(item(node, following, classes, module))
    json.dump({"doc": "", "items": items}, sys.stdout, indent="\t", ensure_ascii=False)
    sys.stdout.write("\n")


def unpacked(trees: dict[str, ast.Module], public: set[str]) -> set[str]:
    """The TypedDicts a public call takes its keywords from, as **query: Unpack[SeriesQuery]: a
    reader of the call needs their fields, though the package need not export them."""
    names = set()
    for tree in trees.values():
        for node in tree.body:
            if named(node) not in public:
                continue
            for part in ast.walk(node):
                if isinstance(part, ast.Subscript) and getattr(part.value, "id", "") == "Unpack":
                    names.add(ast.unparse(part.slice))
    return names


def exported(package: Path) -> set[str]:
    tree = ast.parse((package / "__init__.py").read_text(encoding="utf-8"))
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(getattr(t, "id", "") == "__all__" for t in node.targets):
            return {elt.value for elt in node.value.elts}  # type: ignore[attr-defined]
    return set()


def exported_whole(package: Path) -> set[str]:
    """The modules __init__ imports as modules, `from . import limits`, rather than names from them:
    tinystore.sql is the function sql, not the module."""
    tree = ast.parse((package / "__init__.py").read_text(encoding="utf-8"))
    return {
        alias.asname or alias.name
        for node in tree.body
        if isinstance(node, ast.ImportFrom) and node.module is None and node.level == 1
        for alias in node.names
    }


def kept_by_store(package: Path) -> set[str]:
    """The classes whose instances Store sets for a program in __init__: self.kv = Kv(link), and not self._link."""
    tree = ast.parse((package / "store.py").read_text(encoding="utf-8"))
    kept = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Call):
            target = node.targets[0]
            if isinstance(target, ast.Attribute) and getattr(target.value, "id", "") == "self" and public(target.attr):
                kept.add(getattr(node.value.func, "id", ""))
    return kept


def named(node: ast.stmt) -> str:
    if isinstance(node, ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef):
        return node.name
    if isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name):
        return node.targets[0].id
    if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
        return node.target.id
    return ""


def item(node: ast.stmt, following: ast.stmt | None, classes: Classes, module: str) -> dict:
    if isinstance(node, ast.ClassDef):
        return klass(node, classes, module)
    if isinstance(node, ast.Assign | ast.AnnAssign):
        return {"name": named(node), "code": ast.unparse(node), "doc": markdown(docstring_after(following))}
    return {"name": node.name, "code": signature(node), "doc": markdown(ast.get_docstring(node))}  # type: ignore[attr-defined]


def docstring_after(node: ast.stmt | None) -> str | None:
    """The string a module documents the assignment before it with."""
    if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
        return node.value.value
    return None


def constants(module: str, tree: ast.Module) -> dict:
    """A module of constants the package exports whole, as tinystore.limits."""
    lines = [ast.unparse(node) for node in tree.body if isinstance(node, ast.AnnAssign | ast.Assign)]
    return {"name": module, "code": "\n".join(lines), "doc": markdown(ast.get_docstring(tree))}


class Classes:
    """The package's classes, each found by the name a module knows it by, so that a class shows what its bases give it."""

    def __init__(self, package: Path, public: set[str]) -> None:
        self._trees = {path.stem: ast.parse(path.read_text(encoding="utf-8")) for path in package.glob("*.py")}
        self._public = public

    def bases(self, node: ast.ClassDef, module: str) -> list[tuple[ast.ClassDef, str]]:
        """The classes of the package that node extends, each with its module."""
        found = (self._find(base_name(base), module) for base in node.bases)
        return [base for base in found if base is not None]

    def unlisted(self, node: ast.ClassDef, module: str) -> set[str]:
        """Those of its bases no page lists: the class is written without them, and with their fields."""
        return {base.name for base, _ in self.bases(node, module) if base.name not in self._public}

    def _find(self, name: str, module: str) -> tuple[ast.ClassDef, str] | None:
        tree = self._trees.get(module)
        for node in tree.body if tree else []:
            if isinstance(node, ast.ClassDef) and node.name == name:
                return node, module
            if isinstance(node, ast.ImportFrom) and node.level == 1 and node.module:
                for alias in node.names:
                    if (alias.asname or alias.name) == name:
                        return self._find(alias.name, node.module)
        return None


def base_name(base: ast.expr) -> str:
    """`TxQueue` of `class Queue[T](TxQueue[T])`."""
    return getattr(base.value if isinstance(base, ast.Subscript) else base, "id", "")


def klass(node: ast.ClassDef, classes: Classes, module: str) -> dict:
    unlisted = classes.unlisted(node, module)
    lines = [head(node, unlisted), *("    " + line for line in fields(node, classes, module))]
    if len(lines) == 1:
        lines.append("    ...")
    return {
        "name": node.name,
        "code": "\n".join(lines),
        "doc": markdown(ast.get_docstring(node)),
        "members": methods(node, node.name, classes, module),
    }


def fields(node: ast.ClassDef, classes: Classes, module: str) -> list[str]:
    """A class's public fields, after those of its bases no page lists, each once."""
    unlisted = classes.unlisted(node, module)
    lines = [
        line for base, where in classes.bases(node, module) if base.name in unlisted for line in fields(base, classes, where)
    ]
    body = node.body
    annotated = {
        child.target.id for child in body if isinstance(child, ast.AnnAssign) and isinstance(child.target, ast.Name)
    }
    for at, child in enumerate(body):
        if isinstance(child, ast.AnnAssign) and isinstance(child.target, ast.Name) and public(child.target.id):
            lines.append(field(child, body[at + 1] if at + 1 < len(body) else None))
        elif isinstance(child, ast.FunctionDef) and child.name == "__init__":
            lines.extend(set_in_init(child, annotated))
    # what a class says of a field stands over what its base said
    return list({line.partition(":")[0]: line for line in lines}.values())


def methods(node: ast.ClassDef, owner: str, classes: Classes, module: str) -> list[dict]:
    """A class's public calls, its bases' first, each as the class nearest to it writes it."""
    own: list[dict] = []
    for child in node.body:
        if isinstance(child, ast.FunctionDef | ast.AsyncFunctionDef) and public(child.name):
            add_method(own, owner, child)
    members = {
        member["name"]: member
        for base, where in reversed(classes.bases(node, module))
        for member in methods(base, owner, classes, where)
    }
    return list((members | {member["name"]: member for member in own}).values())


def set_in_init(init: ast.FunctionDef, annotated: set[str]) -> list[str]:
    """The public attributes __init__ sets, as fields, each with the type it can be told by:
    `self.metrics = Metrics(link)`, `self.size = size` of a parameter's annotation,
    `self.etag = info.etag` of a field of the parameter's class. One the class body annotates
    is listed there already, as `notes: list[str]` above `self.notes = notes`."""
    params = {arg.arg: ast.unparse(arg.annotation) for arg in init.args.args + init.args.kwonlyargs if arg.annotation}
    lines = []
    body = init.body
    for at, child in enumerate(body):
        if not isinstance(child, ast.Assign):
            continue
        target = child.targets[0]
        if isinstance(target, ast.Attribute) and target.attr in annotated:
            continue
        kind = type_of(child.value, params)
        if isinstance(target, ast.Attribute) and getattr(target.value, "id", "") == "self" and public(target.attr) and kind:
            line = f"{target.attr}: {kind}"
            following = body[at + 1] if at + 1 < len(body) else None
            doc = docstring_after(following)
            lines.append(line if doc is None else f"{line}  # {' '.join(doc.split())}")
    return lines


def type_of(value: ast.expr, params: dict[str, str]) -> str:
    if isinstance(value, ast.Call):
        return getattr(value.func, "id", "")
    if isinstance(value, ast.Name):
        return params.get(value.id, "")
    if isinstance(value, ast.Attribute) and isinstance(value.value, ast.Name):
        return FIELDS.get(params.get(value.value.id, ""), {}).get(value.attr, "")
    return ""


# every class's annotated fields, by its name, across the modules read: what
# `self.etag = info.etag` is when `info: FileInfo`
FIELDS: dict[str, dict[str, str]] = {}


def read_fields(tree: ast.Module) -> None:
    for node in tree.body:
        if isinstance(node, ast.ClassDef):
            FIELDS[node.name] = {
                child.target.id: ast.unparse(child.annotation)
                for child in node.body
                if isinstance(child, ast.AnnAssign) and isinstance(child.target, ast.Name)
            }


def head(node: ast.ClassDef, unlisted: set[str]) -> str:
    """The class line and its decorators, the body and the bases no page lists left out."""
    shell = copy.copy(node)
    shell.bases = [base for base in node.bases if base_name(base) not in unlisted]
    shell.body = [ast.Expr(ast.Constant(...))]
    text = ast.unparse(shell)
    return text[: text.rindex("\n")]


def field(node: ast.AnnAssign, following: ast.stmt | None) -> str:
    """A field and, after it as a comment, the string a dataclass documents it with."""
    line = ast.unparse(node)
    if isinstance(following, ast.Expr) and isinstance(following.value, ast.Constant):
        if isinstance(following.value.value, str):
            line += "  # " + " ".join(following.value.value.split())
    return line


def add_method(members: list[dict], owner: str, node: ast.FunctionDef | ast.AsyncFunctionDef) -> None:
    """A method, its overloads gathered under one name with the docstring one of them has."""
    name = f"{owner}.{node.name}"
    doc = markdown(ast.get_docstring(node))
    if members and members[-1]["name"] == name:
        members[-1]["code"] += "\n" + signature(node)
        members[-1]["doc"] = members[-1]["doc"] or doc
        return
    members.append({"name": name, "code": signature(node), "doc": doc})


def signature(node: ast.FunctionDef | ast.AsyncFunctionDef) -> str:
    """The def as a stub writes it, self left out, wrapped one parameter a line past 88 columns."""
    decorators = [f"@{ast.unparse(d)}" for d in node.decorator_list]
    prefix = "async def" if isinstance(node, ast.AsyncFunctionDef) else "def"
    types = f"[{', '.join(ast.unparse(t) for t in node.type_params)}]" if node.type_params else ""
    returns = f" -> {ast.unparse(node.returns)}" if node.returns else ""
    params = parameters(node.args)
    line = f"{prefix} {node.name}{types}({', '.join(params)}){returns}: ..."
    if len(line) > 88:
        inner = "".join(f"    {p},\n" for p in params)
        line = f"{prefix} {node.name}{types}(\n{inner}){returns}: ..."
    return "\n".join([*decorators, line])


def parameters(args: ast.arguments) -> list[str]:
    positional = [*args.posonlyargs, *args.args]
    defaults = [None] * (len(positional) - len(args.defaults)) + list(args.defaults)
    out = [param(a, d) for a, d in zip(positional, defaults, strict=True)]
    if args.posonlyargs:
        out.insert(len(args.posonlyargs), "/")
    if args.vararg:
        out.append("*" + param(args.vararg, None))
    elif args.kwonlyargs:
        out.append("*")
    out.extend(param(a, d) for a, d in zip(args.kwonlyargs, args.kw_defaults, strict=True))
    if args.kwarg:
        out.append("**" + param(args.kwarg, None))
    if positional and positional[0].arg in ("self", "cls"):
        out.pop(0)
    return out


def param(arg: ast.arg, default: ast.expr | None) -> str:
    text = arg.arg
    if arg.annotation:
        text += f": {ast.unparse(arg.annotation)}"
    if default is not None:
        text += f" = {ast.unparse(default)}" if arg.annotation else f"={ast.unparse(default)}"
    return text


def public(name: str) -> bool:
    return not name.startswith("_")


def markdown(text: str | None) -> str:
    """A docstring as markdown: reST's literal block, after ::, becomes an indented code block; a :: alone on its line says nothing."""
    if not text:
        return ""
    return re.sub(r"::\n", ":\n", re.sub(r"(?m)^::\n\n", "", text)).strip()


if __name__ == "__main__":
    main()
