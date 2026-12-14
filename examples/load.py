"""Run with python examples/load.py from a local installation."""

from pathlib import Path

from doctwill import Loader

path = Path(__file__).with_name("inventory.csv")
loader = Loader()
print(loader.load(path).content)

for code, site, count, note in loader.rows(path):
    print(code, site, count, note)
