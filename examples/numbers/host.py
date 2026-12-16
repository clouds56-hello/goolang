"""Load the compiled numbers library with a matching CPython interpreter."""

import importlib.util
from pathlib import Path
import sys


def load_library(path):
  spec = importlib.util.spec_from_file_location("goo_numbers", path)
  library = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(library)
  return library


if __name__ == "__main__":
  default = Path(__file__).parent / "build" / "numbers.pyc"
  api = load_library(Path(sys.argv[1]) if len(sys.argv) > 1 else default)
  print("gcd", api.gcd(54, 24))
  print(api.describe(api.SMALLEST_PRIME))
  print(api.describe(97))
