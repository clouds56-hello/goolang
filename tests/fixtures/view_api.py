events = []


class Box:
  def __init__(self, label):
    self.label = label
    self.note = "ok"
    self.next = None
    self.child = None

  @property
  def run(self):
    events.append("read")
    return self.child

  def __call__(self, value):
    events.append("call")
    return self.label + str(value)

  @property
  def current(self):
    return self

  def select(self, n):
    return self

  def base(self):
    return self

  def plain(self):
    return self

  def through(self):
    return self

  def update(self, value):
    self.label = value
    return self


def accept(box):
  return isinstance(box, Box)


def optional(box):
  return box is None or accept(box)


def describe(box):
  return "text"
