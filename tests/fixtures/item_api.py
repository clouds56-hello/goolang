events = []
failure = LookupError("lost item")


class Entry:
  def __init__(self, value):
    self.value = value

  def __call__(self, x):
    events.append(("call", x))
    return self.value + x


class Table:
  def __init__(self, entry):
    self.data = [entry]

  def __getattribute__(self, key):
    if key == "__getitem__":
      raise AssertionError("subscripting must use Python's special method lookup")
    return super().__getattribute__(key)

  def __getitem__(self, key: int) -> int:
    events.append(("read", key))
    if key == 42:
      raise failure
    if key == (2, "name"):
      return self.data[0]
    if key == (0, 1):
      return "axes"
    return self.data[key]

  def __setitem__(self, key, value):
    events.append(("write", key, value))
    if key == "append":
      self.data.append(value)
    else:
      self.data[key] = value
