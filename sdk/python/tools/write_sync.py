"""Writes tinystore.sync from the async modules: every handle's calls again, without await.

    cd sdk/python && uv run --frozen python tools/write_sync.py

It reads the sources with ast. A class with an async call, or one whose call
gives such a class, gets a twin of its name whose methods have the same
parameters and docstrings, and whose bodies hand the call to the bridge of
``sync/_bridge.py``. A base with such a call is a twin's base too, so a call
that several handles share is written once here as it is there.

``tests/test_sync_written.py`` fails while what is written differs from what
this writes, so that no async call goes without its twin.
"""

from __future__ import annotations

import ast
import builtins
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

PACKAGE = Path(__file__).parent.parent / "src" / "tinystore"
MODULES = [
    "blobs",
    "channels",
    "clock",
    "config",
    "directory",
    "instruments",
    "jobs",
    "kv",
    "limits",
    "_live",
    "locks",
    "logger",
    "logs",
    "metrics",
    "mirror",
    "once",
    "_openers",
    "query",
    "records",
    "search",
    "sql",
    "store",
    "tx",
]

PASSED = {"Calls", "Instruments", "LiveLink", "LogLink", "Runner", "Source", "Timing"}
"""Classes with an async call a program makes none of, or has a plain form of beside it."""

ON_LOOP = {
    ("Queue", "work"),
    ("Run", "set_progress"),
    ("Store", "alert"),
    ("Store", "log_handler"),
    ("Store", "logger"),
    ("Store", "schedule"),
}
"""The plain calls that start something on the loop, and so run there."""

AHEAD = {("Bucket", "all"), ("Files", "all"), ("Queue", "all"), ("Reading", "each")} | {
    ("Query", "each"),
    ("Reads", "all"),
    ("SeriesPage", "__aiter__"),
    ("AggregatePage", "__aiter__"),
    ("ComparePage", "__aiter__"),
}
"""The walks over what is there already: what is at hand of one comes in one trip to the loop."""

IN_THREADS = {"check", "handler"}
"""The functions a worker calls, which the async module runs in threads by itself; the others run in the caller's."""

CALLED_AT_ONCE = {"replace", "visible"}
"""The functions the async module calls itself, before the call that was given them returns."""

BY_THREAD_TOO = {("Channel", "subscribe")}
"""Where a handler is the loop's to call, and so handed over as any other function."""

ATTRIBUTES = {
    ("FileBytes", "size"): "int",
    ("StoredFile", "path"): "str",
    ("StoredFile", "etag"): "str",
    ("StoredFile", "content_type"): "str",
    ("StoredFile", "last_modified"): "datetime",
    ("StoredFile", "expires"): "datetime | None",
    ("StoredFile", "meta"): "dict[str, str]",
    ("Slot", "expires"): "datetime",
    ("Store", "metrics"): "Metrics",
    ("Store", "clock"): "Clock",
    ("Branch", "name"): "str",
    ("Log", "name"): "str",
    ("TableChanges", "table"): "str",
    ("TxEvents", "stream"): "str",
    ("TxQueue", "name"): "str",
    ("StoreTxQueue", "name"): "str",
    ("Table", "name"): "str",
    ("VisibleTable", "name"): "str",
}
"""The types of attributes set from what ast cannot follow."""

MORE = {"search": ["and_", "or_"]}
"""Functions a program takes from a module itself, beside what the package exports."""

NEVER_EXPORTED = {
    "Answered",
    "Keeping",
    "FilesOptions",
    "QueueOptions",
    "ScheduleOptions",
    "LoggerOptions",
    "JobOp",
} | {
    "LogConfig",
    "OnceOpens",
    "Parts",
    "Placeholders",
    "ReadAt",
    "SlotParts",
    "Home",
    "Ordered",
}
"""Public names of the modules that are the SDK's own."""

INSIDE = {"Appending", "Source"}
"""Dataclasses with a handle in them that a program never makes."""

BLOCKS = {"Holding"}
"""The blocks that keep to one task of the loop's from their start to their end."""

HEADER = '"""{title}\n\nWritten by tools/write_sync.py from {module}.py: change that, and run it again.\n"""\n\n'


@dataclass
class Module:
    name: str
    tree: ast.Module
    defined: dict[str, ast.stmt] = field(default_factory=dict[str, ast.stmt])
    imported: dict[str, tuple[str, str]] = field(default_factory=dict[str, tuple[str, str]])
    """each name imported: the module it came from, a dot for the package's own, and its name there"""


def read(name: str) -> Module:
    module = Module(name, ast.parse((PACKAGE / f"{name}.py").read_text(encoding="utf-8")))
    for node in ast.walk(module.tree):
        if isinstance(node, ast.ImportFrom):
            source = "." * node.level + (node.module or "")
            module.imported.update({each.asname or each.name: (source, each.name) for each in node.names})
        elif isinstance(node, ast.Import):
            module.imported.update({each.asname or each.name: ("", each.name) for each in node.names})
    for node in module.tree.body:
        name_of = named(node)
        if name_of:
            module.defined[name_of] = node
    return module


def named(node: ast.stmt) -> str:
    match node:
        case ast.ClassDef() | ast.FunctionDef() | ast.AsyncFunctionDef():
            return node.name
        case ast.TypeAlias():
            return node.name.id
        case ast.Assign(targets=[ast.Name(id=name)]):
            return name
        case ast.AnnAssign(target=ast.Name(id=name)):
            return name
        case _:
            return ""


def names_in(node: ast.AST | None) -> set[str]:
    return set() if node is None else {each.id for each in ast.walk(node) if isinstance(each, ast.Name)}


type Call = ast.FunctionDef | ast.AsyncFunctionDef


def methods_of(node: ast.ClassDef) -> list[Call]:
    """A class's calls that a program makes, the overloads of each before it."""
    wanted = {"__aenter__", "__aexit__", "__aiter__"}
    return [
        each
        for each in node.body
        if isinstance(each, ast.FunctionDef | ast.AsyncFunctionDef)
        and (each.name in wanted or not each.name.startswith("_"))
    ]


def bases_of(node: ast.ClassDef) -> list[str]:
    """The names of a class's bases, without the type parameters they are given."""
    return [ast.unparse(base.value if isinstance(base, ast.Subscript) else base) for base in node.bases]


WALKS = {"AsyncIterator", "AsyncGenerator"}


def twins_of(modules: dict[str, Module]) -> dict[str, str]:
    """The classes that get a twin, each with its module.

    One with a call to await, its own or a base's, one that gives such a
    class, and each base of these that has a call.
    """
    classes = {
        name: node
        for module in modules.values()
        for name, node in module.defined.items()
        if isinstance(node, ast.ClassDef) and name not in PASSED and not name.startswith("_") and not is_typed(node)
    }
    homes = {
        name: module.name
        for module in modules.values()
        for name, node in module.defined.items()
        if node is classes.get(name)
    }

    def awaits(node: ast.ClassDef) -> bool:
        if any(awaits(classes[each]) for each in bases_of(node) if each in classes):
            return True
        return any(
            isinstance(each, ast.AsyncFunctionDef) or names_in(each.returns) & WALKS for each in methods_of(node)
        )

    twins = {name for name, node in classes.items() if awaits(node)}
    while True:
        more = {
            name
            for name, node in classes.items()
            if name not in twins and any(names_in(each.returns) & twins for each in methods_of(node))
        }
        bases = {base for name in twins for base in bases_of(classes[name])}
        more |= {base for base in bases - twins if base in classes and methods_of(classes[base])}
        if not more:
            return {name: homes[name] for name in twins}
        twins |= more


def is_typed(node: ast.ClassDef) -> bool:
    """Whether a class is a TypedDict, which holds no call; one shares its name with a handle."""
    fields = {"Aggregated", "Counted", "Named", "Query", "Sessioned", "SeriesQuery", "TailQuery", "Topped", "TypedDict"}
    return bool({name for base in node.bases for name in names_in(base)} & fields) and node.name != "Table"


class Spelled(ast.NodeTransformer):
    """A type as the twin has it: an awaitable its answer, an async iterator a plain one."""

    def visit_Subscript(self, node: ast.Subscript) -> ast.expr:
        name = getattr(node.value, "id", "")
        if name == "Awaitable":
            return self.visit(node.slice)
        if name in ("AsyncIterator", "AsyncGenerator"):
            return ast.Subscript(ast.Name("Iterator"), self.visit(node.slice), ast.Load())
        self.generic_visit(node)
        return node

    def visit_BinOp(self, node: ast.BinOp) -> ast.expr:
        """A union, each part of it once, and none that only an async program gives."""
        parts: list[ast.expr] = []
        for each in (node.left, node.right):
            spelled = self.visit(each)
            for part in union_of(spelled):
                if ast.dump(part) not in [ast.dump(known) for known in parts] and not only_async(part):
                    parts.append(part)
        joined = parts[0]
        for part in parts[1:]:
            joined = ast.BinOp(joined, ast.BitOr(), part)
        return joined

    def visit_Name(self, node: ast.Name) -> ast.expr:
        return ast.Name(node.id.removeprefix("Sync"))


def union_of(node: ast.expr) -> list[ast.expr]:
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitOr):
        return [*union_of(node.left), *union_of(node.right)]
    return [node]


def only_async(node: ast.expr) -> bool:
    return isinstance(node, ast.Subscript) and getattr(node.value, "id", "") == "AsyncIterable"


def spelled(node: ast.expr) -> ast.expr:
    return Spelled().visit(ast.parse(ast.unparse(node), mode="eval").body)


_CODE = [
    (re.compile(r"\bawait "), ""),
    (re.compile(r"\basync (?=(with|for|def)\b)"), ""),
    (re.compile(r"\btinystore\.sync\.Run\b"), "tinystore.Run"),
]
"""What a docstring's code loses."""

_IS_CODE = re.compile(r"(    .*|[\w, ]+ = await .*|await .*|async .*)")
"""A docstring's line of code: an indented one, or one that awaits."""

SAID = {
    "cancels it at its next await, as ``asyncio.timeout`` does, and the block ends LostError; one lost after its last "
    "await ends it LostError too, since another holder may have run beside it.": (
        "does not stop it, since nothing stops a thread: the\nblock's end is LostError, since another holder may have "
        "run beside it."
    ),
    "A cancel that takes the job while it runs cancels its handler's task; so does its timeout, after which "
    "``stopped`` is True.": (
        "A cancel that takes the job while it runs, and its timeout, make ``stopped``\nTrue and the next call of the "
        "store CallCancelledError."
    ),
    "A plain function runs in a thread, so that one that blocks holds up neither the loop nor another handler. Its "
    "``run`` is that of ``tinystore.sync``: ``run.step(...)`` without await. Nothing stops a thread,": (
        "Each run has a thread of its own. Nothing stops a thread,"
    ),
    "A plain handler runs in a thread, as one of ``work`` does.": "Each run has a thread of its own.",
    "as a queue's work does, and a plain handler runs in a thread as one of ``work`` does.": (
        "as a queue's work does, each run in a thread of its own."
    ),
    "A plain one runs in a thread, as a handler of ``work``.": "Each check has a thread of its own.",
    "A plain function runs in a thread, its tx that of ``tinystore.sync``, whose calls it makes without await.": (
        "It runs in the thread that calls this."
    ),
    "The handler may be async, and a plain one that blocks holds the loop: ``await asyncio.to_thread(...)`` in an "
    "async one.": "The handler runs in a thread of its own.",
    "a large file is read a chunk at a time with async for.": "a large file is read a chunk at a time with for.",
    "It may be async, is never called": "It runs in a thread of its own, is never called",
    "It may be async. A change": "It runs in the thread that\ncalls this. A change",
    "A running one's handler task is cancelled,": "A running one's handler is told to stop,",
    "A cancel or a timeout around it, such as ``asyncio.timeout``, stops it at once and keeps no connection; the "
    "``CancelledError`` carries a note of what it waited for.": "A Ctrl-C stops it at once and keeps no connection.",
    "A cancel or a timeout around it stops it as it stops ``open``.": "A Ctrl-C stops it as it stops ``open``.",
}
"""What a docstring says of the loop, and what is so in a thread."""

_said = {re.compile(r"\s+".join(map(re.escape, text.split()))): into for text, into in SAID.items()}
met: set[str] = set()
"""the sentences of SAID found, all of which are once every module is written"""


def without_await(text: str) -> str:
    """A docstring as it is so for a thread: its code without await, its words on the loop changed."""
    for pattern, into in _said.items():
        text, found = pattern.subn(lambda _, into=into: f"{into}\0", text)
        if found:
            met.add(pattern.pattern)
            # what followed the words begins a line of its own, since theirs may be longer now
            text = re.sub(r"\0[ \n](?=\S)", "\n", text).replace("\0", "")

    def plain(code: str) -> str:
        for pattern, into in _CODE:
            code = pattern.sub(into, code)
        return code

    lines = [plain(line) if _IS_CODE.fullmatch(line) else line for line in text.split("\n")]
    text = re.sub(r"``[^`]+``", lambda found: plain(found[0]), "\n".join(lines))
    return re.sub(r"\ban (``(?:with|for)\b)", r"a \1", text)


def docstring(node: ast.AST, indent: str) -> str:
    """A docstring as the twin has it, its code without await."""
    text = ast.get_docstring(node, clean=True)  # type: ignore[arg-type]
    if not text:
        return ""
    text = without_await(text)
    lines = [f"{indent}{line}" if line else "" for line in text.replace("\\", "\\\\").split("\n")]
    closing = f'\n{indent}"""' if len(lines) > 1 else '"""'
    return f'{indent}"""' + "\n".join(lines).strip() + closing + "\n"


@dataclass
class Writer:
    """Writes one module's twin."""

    module: Module
    modules: dict[str, Module]
    twins: dict[str, str]
    """each class with a twin, and its module"""
    exported: set[str]
    used: set[str] = field(default_factory=set[str])
    """the names its annotations mention"""
    helpers: set[str] = field(default_factory=set[str])
    async_ones: set[str] = field(default_factory=set[str])
    """the names of the async module it calls or stands for"""
    bases: set[str] = field(default_factory=set[str])
    """the twins its classes stand on"""
    private: set[str] = field(default_factory=set[str])
    """the async module's own defaults it takes over"""

    def theirs(self, name: str) -> str:
        """The async module's thing of a name, imported under an underscore beside its twin."""
        self.async_ones.add(name)
        return f"_{name}"

    def type(self, node: ast.expr | None) -> str:
        if node is None:
            return "Any"
        made = spelled(node)
        self.used |= names_in(made)
        return ast.unparse(made)

    def write(self) -> str:
        body = [
            self.twin(node) for name, node in self.module.defined.items() if self.twins.get(name) == self.module.name
        ]
        body += [self.function(node) for node in self.functions()]
        given = [self.given(node) for node in self.holders()]
        doc = (ast.get_docstring(self.module.tree) or "").split("\n")[0]
        header = HEADER.format(title=doc, module=self.module.name)
        text = "\n\n".join([*given, *body])
        return f"{header}from __future__ import annotations\n\n{self.imports()}\n\n{text}\n"

    def functions(self) -> list[Call]:
        """The module's own functions that a program calls and that touch a handle, each overload before its last."""
        return [
            node
            for node in self.module.tree.body
            if isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef)
            and node.name in self.exported
            and (isinstance(node, ast.AsyncFunctionDef) or names_in(node.returns) & self.twins.keys())
        ]

    def holders(self) -> list[ast.ClassDef]:
        """The dataclasses a program makes with a handle in them."""
        return [
            node
            for name, node in self.module.defined.items()
            if isinstance(node, ast.ClassDef)
            and name in self.exported
            and name not in self.twins
            and any(
                isinstance(each, ast.AnnAssign)
                and names_in(each.annotation) & self.twins.keys()
                and not getattr(each.target, "id", "_").startswith("_")
                for each in node.body
            )
            and name not in INSIDE
        ]

    def given(self, node: ast.ClassDef) -> str:
        self.helpers |= {"stands_for"}
        lines = [f"@dataclass(frozen=True, slots=True)\nclass {node.name}:", docstring(node, "    ")]
        for each in node.body:
            if isinstance(each, ast.AnnAssign):
                value = "" if each.value is None else f" = {ast.unparse(each.value)}"
                lines.append(f"    {ast.unparse(each.target)}: {self.type(each.annotation)}{value}")
        lines.append(f"\n\nstands_for({node.name}, {self.theirs(node.name)})")
        return "\n".join(lines)

    def twin(self, node: ast.stmt) -> str:
        assert isinstance(node, ast.ClassDef)
        if node.name == "LogHandler":
            self.helpers.add("bare")
            self.async_ones.add("LogHandler")
            return LOG_HANDLER
        parameters = type_parameters(node)
        followed = [(name, base) for name, base in zip(bases_of(node), node.bases, strict=True) if name in self.twins]
        self.bases |= {name for name, _ in followed}
        bases = ", ".join(ast.unparse(base) for _, base in followed) or "Handle"
        head = f"class {node.name}{parameters}({bases}, of={self.theirs(node.name)}):"
        parts = [head, docstring(node, "    "), *self.attributes(node)]
        parts += [self.method(node, each) for each in self.said_once(node, methods_of(node))]
        parts += [
            f"    {ast.unparse(each)}"
            for each in node.body
            if isinstance(each, ast.Assign) and isinstance(each.value, ast.Name) and names_in(each.targets[0]) != set()
        ]
        parts.append(ALSO.get(node.name, ""))
        return "\n".join(parts)

    def said_once(self, owner: ast.ClassDef, calls: list[Call]) -> list[Call]:
        """The calls, without the overloads that say the same once they are spelled without await.

        One left alone is no overload: the call itself takes its parameters.
        """
        out: list[Call] = []
        for name in dict.fromkeys(each.name for each in calls):
            *overloads, last = [each for each in calls if each.name == name]
            heads = {self.head(each, name, type_parameters(each)): each for each in overloads}
            if (owner.name, name) in SPECIAL or len(heads) == 1:
                for only in heads.values():
                    last.args, last.returns, last.type_params = only.args, only.returns, only.type_params
                heads = {}
            out += [*heads.values(), last]
        return out

    def attributes(self, node: ast.ClassDef) -> list[str]:
        """What a program reads of a handle, each as a property."""
        found: dict[str, tuple[str, str]] = {}
        for at, each in enumerate(node.body):
            if isinstance(each, ast.AnnAssign) and isinstance(each.target, ast.Name) and each.target.id[0] != "_":
                found[each.target.id] = (self.type(each.annotation), following(node.body, at))
        for init in node.body:
            if not isinstance(init, ast.FunctionDef) or init.name != "__init__":
                continue
            given = {arg.arg: arg.annotation for arg in [*init.args.args, *init.args.kwonlyargs]}
            for at, each in enumerate(init.body):
                target = getattr(each, "target", None) or next(iter(getattr(each, "targets", [])), None)
                if not isinstance(target, ast.Attribute) or target.attr.startswith("_"):
                    continue
                found[target.attr] = (self.attribute(node, target.attr, each, given), following(init.body, at))
        return [self.property(name, type_, doc) for name, (type_, doc) in found.items()]

    def attribute(self, node: ast.ClassDef, name: str, statement: ast.stmt, given: dict[str, ast.expr | None]) -> str:
        known = ATTRIBUTES.get((node.name, name))
        if known is not None:
            return self.type(ast.parse(known, mode="eval").body)
        if isinstance(statement, ast.AnnAssign):
            return self.type(statement.annotation)
        value = getattr(statement, "value", None)
        if isinstance(value, ast.Name) and given.get(value.id) is not None:
            return self.type(given[value.id])
        raise SystemExit(f"{self.module.name}.{node.name}.{name}: say its type in ATTRIBUTES")

    def property(self, name: str, type_: str, doc: str) -> str:
        value = f"self._it.{name}"
        if re.search(r"\w+", type_) and set(re.findall(r"\w+", type_)) & self.twins.keys():
            value = f"self._bridge.wrap({value})"
        said = f'        """{doc}"""\n' if doc else ""
        return f"    @property\n    def {name}(self) -> {type_}:\n{said}        return {value}\n"

    def method(self, owner: ast.ClassDef, node: Call) -> str:
        if node.name in ("__aenter__", "__aexit__"):
            return self.block(owner, node)
        decorators = [ast.unparse(each) for each in node.decorator_list]
        head = self.head(node, "__iter__" if node.name == "__aiter__" else node.name, type_parameters(node))
        before = "".join(f"    @{each}\n" for each in decorators)
        if "overload" in decorators:
            self.used.add("overload")
            return f"{before}    {head} ...\n"
        if (owner.name, node.name) in SPECIAL:
            return SPECIAL[(owner.name, node.name)].format(doc=docstring(node, "        "))
        doc = docstring(node, "        ")
        if "property" in decorators:
            value = self.wrapped(f"self._it.{node.name}", node.returns)
            return f"{before}    {head}\n{doc}        return {value}\n"
        return f"{before}    {head}\n{doc}        {self.body(owner, node)}\n"

    def head(self, node: Call, name: str, parameters: str) -> str:
        args = ast.parse(f"def f({ast.unparse(node.args)}): ...").body[0]
        assert isinstance(args, ast.FunctionDef)
        each = [*args.args.posonlyargs, *args.args.args, *args.args.kwonlyargs, args.args.vararg, args.args.kwarg]
        for arg in each:
            if arg is not None and arg.annotation is not None:
                arg.annotation = spelled(arg.annotation)
                if name == "with_":
                    arg.annotation = self.either(arg.annotation)
                self.used |= names_in(arg.annotation)
        args.args.kw_defaults = [each and self.default(each) for each in args.args.kw_defaults]
        return f"def {name}{parameters}({ast.unparse(args.args)}) -> {self.type(node.returns)}:"

    def either(self, node: ast.expr) -> ast.expr:
        """A handle a transaction takes in: this module's, or the async one a plain function of an async program has."""
        parts = [ast.unparse(each) for each in union_of(node)]
        parts += [f"_{each}" for each in parts if re.split(r"\W", each)[0] in self.twins]
        return ast.parse(" | ".join(parts), mode="eval").body

    def default(self, node: ast.expr) -> ast.expr:
        """A parameter's default: a constant of the async module by its value, any other object of it by its name."""
        if not isinstance(node, ast.Name):
            return node
        made = self.module.defined.get(node.id)
        value = getattr(made, "value", None)
        if isinstance(value, ast.Constant):
            return value
        self.private.add(node.id)
        return node

    def wrapped(self, value: str, returns: ast.expr | None) -> str:
        return f"self._bridge.wrap({value})" if names_in(returns) & {*self.twins, "Self"} else value

    def body(self, owner: ast.ClassDef, node: Call) -> str:
        """A method's one statement: its call over the bridge."""
        what = f"{owner.name}.{node.name}"
        args = self.arguments(node, what, skip=1, threads=(owner.name, node.name) not in BY_THREAD_TOO)
        call = f"self._it.{node.name}"
        listed = f"({', '.join(args)})"
        key = (owner.name, node.name)
        if names_in(node.returns) & WALKS:
            ahead = ", ahead=True" if key in AHEAD else ""
            source = "self._it" if node.name == "__aiter__" else f"{call}{listed}"
            return f"return self._bridge.walk({source}{ahead})"
        over = f"({', '.join([call, *args])})"
        if isinstance(node, ast.AsyncFunctionDef):
            return f"return {self.wrapped(f'self._bridge.wait{over}', node.returns)}"
        if key in ON_LOOP:
            return f"return {self.wrapped(f'self._bridge.run{over}', node.returns)}"
        return f"return {self.wrapped(f'{call}{listed}', node.returns)}"

    def arguments(self, node: Call, what: str, skip: int, *, threads: bool = True) -> list[str]:
        """What a call hands on of its parameters: a handle as the async one, a function as the loop may call it."""
        args = node.args
        out = [self.argument(each, what, threads) for each in [*args.posonlyargs, *args.args][skip:]]
        if args.vararg is not None:
            out.append(f"*{args.vararg.arg}")
        out += [f"{each.arg}={self.argument(each, what, threads)}" for each in args.kwonlyargs]
        if args.kwarg is not None:
            out.append(f"**{args.kwarg.arg}")
        return out

    def argument(self, arg: ast.arg, what: str, threads: bool) -> str:
        names = names_in(arg.annotation)
        holders = {name for name in names if name in HOLDERS}
        is_function = "Callable" in names or names & {"OnMissed", "OnError"}
        if is_function and arg.arg not in CALLED_AT_ONCE:
            if threads and arg.arg in IN_THREADS:
                self.helpers.add("plain")
                return f'plain({arg.arg}, "{what}: its {arg.arg}")'
            return f'self._bridge.here({arg.arg}, "{what}: its {arg.arg}")'
        if names & self.twins.keys() or holders:
            self.helpers.add("bare")
            return f"bare({arg.arg})"
        return arg.arg

    def block(self, owner: ast.ClassDef, node: Call) -> str:
        """A handle's with: one that keeps to a task of its own, or one whose end is a call as any other."""
        keeps = owner.name in BLOCKS
        self.used |= {"TracebackType", "Self"}
        if node.name == "__aenter__":
            if keeps:
                self.helpers.add("Block")
                returns = self.type(node.returns)
                return (
                    f"    def __enter__(self) -> {returns}:\n"
                    f"        self._block = Block[{returns}](self._bridge, self._it)\n"
                    "        return self._block.enter()\n"
                )
            return (
                "    def __enter__(self) -> Self:\n"
                "        self._bridge.wait(self._it.__aenter__)\n"
                "        return self\n"
            )
        returns = self.type(node.returns)
        call = (
            "return self._block.leave(kind, error, trace)"
            if keeps
            else "self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)"
        )
        return (
            "    def __exit__(\n        self, kind: type[BaseException] | None, error: BaseException | None, "
            f"trace: TracebackType | None\n    ) -> {returns}:\n        {call}\n"
        )

    def function(self, node: Call) -> str:
        """A function of the package's own: open and connect give a store, which the end of the process closes."""
        self.helpers.add("own")
        decorators = "".join(f"@{ast.unparse(each)}\n" for each in node.decorator_list)
        head = self.head(node, node.name, type_parameters(node))
        if "@overload" in decorators:
            self.used.add("overload")
            return f"{decorators}{head} ...\n"
        args = [each.replace("self._bridge", "own()") for each in self.arguments(node, node.name, skip=0)]
        listed = ", ".join([self.theirs(node.name), *args])
        if not isinstance(node, ast.AsyncFunctionDef):
            call = f"own().wrap({self.theirs(node.name)}({', '.join(args)}))"
        else:
            call = f"own().{'opened' if names_in(node.returns) & self.twins.keys() else 'wait'}({listed})"
        return f"{decorators}{head}\n{docstring(node, '    ')}    return {call}\n"

    def imports(self) -> str:
        """The imports of what is written: this module's own exports, and the names its annotations use."""
        name = self.module.name
        here = {each for each, home in self.twins.items() if home == name} | {each.name for each in self.holders()}
        here |= {each.name for each in self.functions()}
        again = sorted((self.exported | set(MORE.get(name, []))) - here)
        lines = ["from typing import TYPE_CHECKING, Any, Self, overload", "from dataclasses import dataclass"]
        if "own" in self.helpers:
            lines.append("from ._own import own")
        bridge = sorted({"Handle"} | (self.helpers & {"Block", "Bridge", "bare", "plain", "stands_for"}))
        lines.append(f"from ._bridge import {', '.join(bridge)}")
        lines += [f"from ..{name} import {each}" for each in again]
        lines += [f"from ..{name} import {each} as _{each}" for each in sorted(self.async_ones)]
        lines += [
            f"from ..{name} import {each}  # pyright: ignore[reportPrivateUsage]" for each in sorted(self.private)
        ]
        others = sorted(each for each in self.bases if self.twins[each] != name)
        lines += [f"from .{self.twins[each]} import {each}" for each in others]
        own_types = ["", "if TYPE_CHECKING:", *self.type_imports(here | set(again) | set(others))]
        extra = {"TxBlock"} if name == "sql" else set[str]()
        listed = ", ".join(f'"{each}"' for each in sorted(here | set(again) | extra))
        return "\n".join([*lines, *own_types, "", f"__all__ = [{listed}]"])

    def type_imports(self, known: set[str]) -> list[str]:
        lines = ["    from types import TracebackType"]
        skipped = known | {"Any", "Self", "overload", "TracebackType"} | set(dir(builtins)) | self.parameters()
        return lines + [f"    {self.type_import(name)}" for name in sorted(self.used - skipped - self.private)]

    def parameters(self) -> set[str]:
        return {
            getattr(each, "name", "")
            for node in ast.walk(self.module.tree)
            for each in getattr(node, "type_params", [])
        }

    def type_import(self, name: str) -> str:
        if name.startswith("_") and name[1:] in self.twins:
            return "" if name[1:] in self.async_ones else f"from ..{self.twins[name[1:]]} import {name[1:]} as {name}"
        if name == "Iterator":
            return "from collections.abc import Iterator"
        source, original = self.module.imported.get(name, ("", ""))
        if name in self.module.defined:
            source, original = f".{self.module.name}", name
        elif not source and not original:
            for other, module in self.modules.items():
                if self.twins.get(name) == other:
                    source, original = f".{module.name}", name
        if not source and not original:
            raise SystemExit(f"{self.module.name}: {name} comes from nowhere known")
        if not source:
            return f"import {original}" + ("" if original == name else f" as {name}")
        if source.startswith("."):
            twin = self.twins.get(original) == source.removeprefix(".") or original in HOLDERS
            source = source if twin else f".{source}"
            source = re.sub(r"^\.sync\.", ".", source)
        return f"from {source} import {original}" + ("" if original == name else f" as {name}")


def following(body: list[ast.stmt], at: int) -> str:
    """The string that documents the statement before it."""
    after = body[at + 1] if at + 1 < len(body) else None
    if isinstance(after, ast.Expr) and isinstance(after.value, ast.Constant) and isinstance(after.value.value, str):
        return after.value.value
    return ""


def type_parameters(node: ast.ClassDef | Call) -> str:
    return f"[{', '.join(ast.unparse(each) for each in node.type_params)}]" if node.type_params else ""


HOLDERS: set[str] = set()

ALSO = {
    "Query": '''
    def _embedded(self) -> Any:
        """The query inside another piece of SQL, which ``sql`` asks of whatever it is given."""
        return self._it._embedded()
''',
    "VisibleTable": '''
    if not TYPE_CHECKING:

        def __getattr__(self, name: str) -> Any:
            """Refuses what a table would do, as the async one does."""
            return getattr(object.__getattribute__(self, "_it"), name)
''',
}
"""What a twin has beside the calls of its class: what the SDK's own modules ask of both."""

LOG_HANDLER = '''class LogHandler(_LogHandler):
    """A logging.Handler that logs into a logger: a record's extra its fields, its logger's name its context."""

    def __init__(self, into: Logger, level: int = 0) -> None:
        super().__init__(bare(into), level)
        self._sync = into

    @property
    def logger(self) -> Logger:  # pyright: ignore[reportIncompatibleMethodOverride]
        """The logger it logs into, whose flush hands its lines over now."""
        return self._sync
'''

SPECIAL = {
    ("Config", "on_change"): """    def on_change(self, watcher: Callable[[T], None]) -> None:
{doc}        relay = self._bridge.relay(watcher, "Config.on_change: its watcher")

        async def watched() -> None:
            self._it.on_change(relay)
            await relay.first()

        self._bridge.wait(watched)
""",
    (
        "Store",
        "log_handler",
    ): """    def log_handler(self, stream: str, level: Level | Levels | None = None, **options: Any) -> LogHandler:
{doc}        from .logger import LogHandler

        return LogHandler(self.logger(stream, level=level, **options))
""",
    ("Database", "tx"): '''    @overload
    def tx(self) -> TxBlock: ...
    @overload
    def tx[R](self, fn: Callable[[SqlTx], R]) -> R: ...
    def tx(self, fn: Callable[[SqlTx], Any] | None = None) -> Any:
        """A transaction that holds the writer, for writes that depend on what its reads found::

            with db.tx() as tx:
                left = tx.scalar(int, "select count from stock where sku = ?", sku)
                tx.exec("update stock set count = ? where sku = ?", left - 1, sku)

        The block's end commits, and an exception rolls back. It lasts five
        seconds at most, past which the store rolls it back; inside it, call
        nothing that waits on the world. Given a function, it runs that in the
        transaction and gives what it returns.
        """
        if fn is None:
            return TxBlock(self._bridge, self._it)
        return self._bridge.wait(self._it.tx, self._bridge.here(fn, "Database.tx: its function"))
''',
}
"""The twins whose call is not the async one without await."""

TX_BLOCK = '''

class TxBlock:
    """A database's transaction for the block of a ``with``, from ``db.tx()``: its end commits."""

    def __init__(self, bridge: Bridge, database: _Database) -> None:
        self._bridge = bridge
        self._database = database
        self._block: Block[_SqlTx] | None = None

    def __enter__(self) -> SqlTx:
        begun = self._database._transaction()  # pyright: ignore[reportPrivateUsage]
        self._block = Block(self._bridge, begun)
        return self._bridge.wrap(self._block.enter())

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        assert self._block is not None
        self._block.leave(kind, error, trace)
'''


def exported_by(module: Module, package: set[str]) -> set[str]:
    """What a module of the package gives a program: what the package exports of it, and the types beside that."""
    found: set[str] = set()
    for name, node in module.defined.items():
        if name.startswith("_") or name in NEVER_EXPORTED:
            continue
        is_type = isinstance(node, ast.TypeAlias) or (
            isinstance(node, ast.ClassDef)
            and (node.decorator_list or any("TypedDict" in names_in(base) for base in node.bases))
        )
        if name in package or is_type or name == "LogHandler":
            found.add(name)
    return found


def written() -> dict[str, str]:
    """Every file of the sync package this writes, by its name, as ruff has still to format it."""
    modules = {name: read(name) for name in MODULES}
    package = ast.parse((PACKAGE / "__init__.py").read_text(encoding="utf-8"))
    names: set[str] = set()
    sources: dict[str, str] = {}
    for node in package.body:
        if isinstance(node, ast.Assign) and getattr(node.targets[0], "id", "") == "__all__":
            names = set(ast.literal_eval(node.value))
        elif isinstance(node, ast.ImportFrom):
            sources.update({each.name: node.module or "" for each in node.names})
    twins = twins_of(modules)
    exported = {name: exported_by(module, names) for name, module in modules.items()}
    HOLDERS.clear()
    for name, module in modules.items():
        HOLDERS.update(each.name for each in Writer(module, modules, twins, exported[name]).holders())
    out: dict[str, str] = {}
    for name, module in modules.items():
        writer = Writer(module, modules, twins, exported[name])
        if name == "sql":
            writer.helpers |= {"Block", "Bridge"}
        text = writer.write() + (TX_BLOCK if name == "sql" else "")
        out[f"{name}.py"] = text
    unsaid = [pattern.pattern for pattern in _said if pattern.pattern not in met]
    if unsaid:
        raise SystemExit(f"no docstring says what SAID changes: {unsaid}")
    given = {name: exported[name] | {each for each, home in twins.items() if home == name} for name in modules}
    out["__init__.py"] = package_of(names, sources, given)
    return out


def package_of(names: set[str], sources: dict[str, str], given: dict[str, set[str]]) -> str:
    """The package's own file: each name from its module here, or from the async one where that has it alone."""
    doc = '''"""TinyStore for Python without asyncio: every handle's calls block the thread that makes them.

::

    import tinystore.sync as tinystore

    store = tinystore.open("data")  # one for the process, called from any thread
    settings = store.bucket("settings", str)
    settings.get("theme")

Written by tools/write_sync.py from the package's own exports: change those, and run it again.
"""
'''
    by_module: dict[str, list[str]] = {}
    for name in sorted(names):
        source = sources[name]
        at = f".{source}" if name in given.get(source, set()) else ".." + source
        by_module.setdefault(at, []).append(name)
    lines = [f"from {at} import {', '.join(each)}" for at, each in sorted(by_module.items())]
    lines.append("from .sql import TxBlock")
    listed = ",\n".join(f'    "{each}"' for each in sorted([*names, "TxBlock"]))
    lines.append("from .._gone import answer_gone")
    asks = "answer_gone(globals())\ndel answer_gone\n"
    return f"{doc}\n" + "\n".join(lines) + f"\n\n__all__ = [\n{listed},\n]\n\n{asks}"


def formatted(files: dict[str, str]) -> dict[str, str]:
    """The files as ruff fixes and formats them, in a directory inside the project, whose settings then hold."""
    with tempfile.TemporaryDirectory(dir=PACKAGE.parent.parent, prefix=".sync-") as made:
        directory = Path(made)
        for name, text in files.items():
            (directory / name).write_text(text, encoding="utf-8", newline="\n")
        ruff = [sys.executable, "-m", "ruff"]
        subprocess.run([*ruff, "format", "--quiet", made], check=True)
        subprocess.run([*ruff, "check", "--fix", "--exit-zero", "--quiet", made], check=True, capture_output=True)
        subprocess.run([*ruff, "format", "--quiet", made], check=True)
        return {name: (directory / name).read_text(encoding="utf-8") for name in files}


def main() -> None:
    for name, text in formatted(written()).items():
        (PACKAGE / "sync" / name).write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
