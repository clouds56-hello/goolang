"""Independently verify all files and RECORD hashes in a Goo wheel."""

import base64
import csv
from email.parser import BytesParser
import hashlib
import io
from pathlib import Path
import sys
import zipfile


path, module, target, *requirements = sys.argv[1:]
name, version, *tags = Path(path).stem.split("-")
assert version == "1.2.0" and name == "wheel_demo"
python = "cp%d%d" % sys.version_info[:2]
native = target != "python"
build = None
if target in ("cuda", "mixed"):
  build = tags.pop(0)
  assert build == f"1{target}"
assert tags[0] == python
if native:
  import platform
  assert tags[1:] == [python, f"linux_{platform.machine()}"]
else:
  assert tags[1:] == ["none", "any"]
info = f"{name}-{version}.dist-info"
payload = module + (".so" if target in ("extension", "cuda") else ".pyc")
files = [payload]
needs_host = any(item.startswith("goo-wasm-host==") for item in requirements)
if target == "mixed":
  files.append(payload + ".native.so")
  if not needs_host:
    files.append(payload + ".wasm.so")
with zipfile.ZipFile(path) as archive:
  assert archive.namelist() == [
    *files, f"{info}/METADATA", f"{info}/WHEEL", f"{info}/RECORD",
  ]
  assert archive.testzip() is None
  for entry in archive.infolist():
    assert entry.date_time == (1980, 1, 1, 0, 0, 0)
    assert entry.create_system == 3
    assert entry.compress_type == zipfile.ZIP_STORED
    assert (entry.external_attr >> 16) & 0o777 == 0o644
  headers = BytesParser().parsebytes(archive.read(f"{info}/WHEEL"))
  assert headers["Wheel-Version"] == "1.0"
  assert headers["Root-Is-Purelib"] == str(not native).lower()
  assert headers["Tag"] == "-".join(tags)
  assert headers.get("Build") == build
  assert headers["Generator"].startswith("goo ")
  metadata = BytesParser().parsebytes(archive.read(f"{info}/METADATA"))
  assert metadata["Metadata-Version"] == "2.1"
  assert metadata["Name"] == "Wheel--Demo" and metadata["Version"] == version
  assert metadata["Requires-Python"] == f"==3.{sys.version_info.minor}.*"
  assert metadata.get_all("Requires-Dist", []) == requirements
  lines = list(csv.reader(io.StringIO(archive.read(f"{info}/RECORD").decode())))
  assert [row[0] for row in lines] == archive.namelist()
  for file, digest, size in lines[:-1]:
    data = archive.read(file)
    check = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode().rstrip("=")
    assert digest == "sha256=" + check and size == str(len(data))
  assert lines[-1] == [f"{info}/RECORD", "", ""]
  if target == "cuda":
    assert b".visible .entry" in archive.read(payload)
  for file in files:
    archive.extract(file, "installed")

sys.path.insert(0, "installed")
if needs_host:
  try:
    import Wheel__Demo
  except ModuleNotFoundError as error:
    assert error.name == "_goo_wasm"
    sys.exit(0)
  raise AssertionError("private Wasm host unexpectedly available")
import Wheel__Demo
assert Wheel__Demo.answer() == 42
assert Wheel__Demo.square(-2.5) == 6.25
