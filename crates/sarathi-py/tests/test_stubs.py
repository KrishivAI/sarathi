# SPDX-License-Identifier: Apache-2.0
"""`sarathi.pyi` says what the module has: the same names, members and parameters."""

import ast
import inspect
from pathlib import Path

import pytest
from test_agent import agent, use

import sarathi

STUB = ast.parse((Path(__file__).parents[1] / "sarathi.pyi").read_text())
Function = ast.FunctionDef | ast.AsyncFunctionDef


def decorated(node: ast.ClassDef | Function, name: str) -> bool:
    return any(isinstance(d, ast.Name) and d.id == name for d in node.decorator_list)


CLASSES = {n.name: n for n in STUB.body if isinstance(n, ast.ClassDef) and not decorated(n, "type_check_only")}
FUNCTIONS = {n.name: n for n in STUB.body if isinstance(n, Function)}


def parameters(node: Function, skip: int) -> list[tuple[str, inspect._ParameterKind, bool]]:
    """Name, kind and whether it has a default, without the first `skip` (`self` or `cls`)."""
    a = node.args
    kinds = inspect.Parameter
    plain: list[tuple[ast.arg, inspect._ParameterKind]] = [(p, kinds.POSITIONAL_ONLY) for p in a.posonlyargs] + [
        (p, kinds.POSITIONAL_OR_KEYWORD) for p in a.args
    ]
    first_default = len(plain) - len(a.defaults)
    found: list[tuple[str, inspect._ParameterKind, bool]] = [
        (p.arg, kind, at >= first_default) for at, (p, kind) in enumerate(plain)
    ][skip:]
    if a.vararg:
        found.append((a.vararg.arg, kinds.VAR_POSITIONAL, False))
    found += [(p.arg, kinds.KEYWORD_ONLY, d is not None) for p, d in zip(a.kwonlyargs, a.kw_defaults, strict=True)]
    if a.kwarg:
        found.append((a.kwarg.arg, kinds.VAR_KEYWORD, False))
    return found


def real_parameters(function: object, skip: int) -> list[tuple[str, inspect._ParameterKind, bool]]:
    signature = inspect.signature(function)  # ty: ignore[invalid-argument-type]
    return [(p.name, p.kind, p.default is not p.empty) for p in signature.parameters.values()][skip:]


def test_the_stub_names_what_the_module_has():
    # With a stub, maturin makes a package around the native module, which is then a name in it.
    public = {n for n, value in vars(sarathi).items() if not n.startswith("_") and not inspect.ismodule(value)}
    assert CLASSES.keys() | FUNCTIONS.keys() == public


@pytest.mark.parametrize("name", CLASSES)
def test_a_class_has_the_members_of_its_stub(name: str):
    real = getattr(sarathi, name)
    members = {n.name: n for n in CLASSES[name].body if isinstance(n, Function)}
    public = {n for n in vars(real) if not n.startswith("_")}
    assert {n for n in members if not n.startswith("_")} == public
    for member, node in members.items():
        if member == "__new__":
            assert parameters(node, 1) == real_parameters(real, 0)
        elif decorated(node, "property"):
            assert inspect.isgetsetdescriptor(vars(real)[member]), member
        elif member.startswith("__") and member != "__call__":
            assert member in vars(real)
        elif member != "__call__":
            assert parameters(node, 1) == real_parameters(vars(real)[member], 1), member


@pytest.mark.parametrize("name", FUNCTIONS)
def test_a_function_has_the_parameters_of_its_stub(name: str):
    assert parameters(FUNCTIONS[name], 0) == real_parameters(getattr(sarathi, name), 0)


def event_keys() -> dict[str, tuple[set[str], set[str]]]:
    """For each event's `type`: the keys it always has, and those it can leave out."""
    classes = {n.name: n for n in STUB.body if isinstance(n, ast.ClassDef)}
    [union] = [n.value for n in STUB.body if isinstance(n, ast.AnnAssign) and ast.unparse(n.target) == "Event"]
    found = {}
    for name in ast.unparse(union).replace("(", "").replace(")", "").split(" | "):  # ty: ignore[invalid-argument-type]
        fields = {
            ast.unparse(f.target): ast.unparse(f.annotation) for f in classes[name].body if isinstance(f, ast.AnnAssign)
        }
        optional = {key for key, annotation in fields.items() if annotation.startswith("NotRequired[")}
        found[ast.literal_eval(fields["type"].removeprefix("Literal[").removesuffix("]"))] = (
            fields.keys() - optional,
            optional,
        )
    return found


def test_events_have_the_keys_of_the_stub():
    @sarathi.tool(subject="path")
    def write(path: str):
        """Write a file."""

    @sarathi.tool
    def drop():
        """Drop."""

    model = [use("write", path="a"), use("drop"), "ok"]
    session = agent(model, write, drop, mode="default", permissions=lambda tool, arguments: "allow").session()
    # The second turn has no reply left, which is an error.
    events = [*session.run("go"), *session.run("again")]
    stub = event_keys()
    for event in events:
        required, optional = stub[event["type"]]
        assert required <= event.keys() <= required | optional, event["type"]
    asked = [event for event in events if event["type"] == "permission_asked"]
    assert [event.get("subject") for event in asked] == ["a", None]
    seen = {event["type"] for event in events}
    assert {"turn_started", "assistant_message", "tool_started", "tool_finished", "error", "done"} <= seen
