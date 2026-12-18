"""Keep the names in the packaged type declarations in step with the extension."""

import ast
import inspect
from pathlib import Path

from doctwill import _native


def test_native_declarations_match_the_extension():
    package = Path(_native.__file__).parent
    assert (package / "py.typed").is_file()
    tree = ast.parse((package / "_native.pyi").read_text(encoding="utf-8"))
    declared = {n.name: n for n in tree.body if isinstance(n, (ast.FunctionDef, ast.ClassDef))}
    actual = {k for k, v in vars(_native).items() if inspect.isclass(v) or inspect.isbuiltin(v)}
    assert actual == declared.keys()

    for name, node in declared.items():
        if isinstance(node, ast.ClassDef):
            cls = getattr(_native, name)
            assert inspect.isclass(cls)
            methods = {n.name for n in node.body if isinstance(n, ast.FunctionDef)}
            # Compare the class's own API, independent of inherited exception
            # methods and the special methods PyO3 generates for the interpreter.
            members = {k for k in vars(cls) if not k.startswith("__")}
            assert members == {k for k in methods if not k.startswith("__")}, name
            assert all(hasattr(cls, k) for k in methods), name
        else:
            assert inspect.isbuiltin(getattr(_native, name)), name
