"""Read-only check that a consumer's statically referenced doc2mark exports resolve in DocTwill."""

import argparse
import ast
import subprocess
from importlib import import_module


def references(source):
    tree = ast.parse(source)
    aliases = {}
    used = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.ImportFrom) and node.module and node.module.split(".")[0] == "doc2mark":
            for binding in node.names:
                path = f"{node.module}.{binding.name}"
                aliases[binding.asname or binding.name] = path
                used.add(path)
        elif isinstance(node, ast.Import):
            for binding in node.names:
                if binding.name.split(".")[0] == "doc2mark":
                    aliases[binding.asname or "doc2mark"] = binding.name if binding.asname else "doc2mark"
                    used.add(binding.name)
    for node in ast.walk(tree):
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id in aliases:
            used.add(f"{aliases[node.value.id]}.{node.attr}")
    return used


def resolve(name):
    path = name.split(".")[1:]
    obj = import_module("doctwill")
    for key in path:
        if hasattr(obj, key):
            obj = getattr(obj, key)
        else:
            obj = import_module(f"{obj.__name__}.{key}")
    return obj


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("consumer")
    ap.add_argument("revision", help="Git commit, tag, or local ref")
    args = ap.parse_args()

    def git(*cmd):
        return subprocess.check_output(["git", "-C", args.consumer, *cmd])

    rev = git("rev-parse", "--verify", f"{args.revision}^{{commit}}").decode().strip()
    print("Consumer", rev)
    inventory = {}
    for path in git("grep", "-zl", "doc2mark", rev, "--", "*.py").decode().strip("\0").split("\0"):
        names = references(git("show", path))
        for name in names:
            inventory.setdefault(name, set()).add(path.split(":", 1)[1].split("/", 1)[0])
    failures = []
    for name, areas in sorted(inventory.items()):
        try:
            resolve(name)
            print(name, sorted(areas))
        except (ImportError, AttributeError) as exc:
            failures.append((name, str(exc)))
    if not inventory or failures:
        raise SystemExit(f"Missing consumer surface: {failures}")
    print(f"Resolved {len(inventory)} import and attribute paths.")


if __name__ == "__main__":
    main()
