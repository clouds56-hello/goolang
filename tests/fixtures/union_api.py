from typing import Optional as Maybe, Union as Either, Self, overload

events = []


class Item:
  def __init__(self, n: int):
    self.n: int = n

  def select(self, take: bool) -> "Self | None":
    if take:
      return self
    return None


class Child(Item):
  pass


def echo(value: Maybe[Item] = None) -> Either[None, Item]:
  events.append(value)
  return value


def identity(value):
  return value


def scalar(value: int | None) -> "Either[int, str, None, int]":
  if value is None:
    return None
  if value < 0:
    return "negative"
  return value


def pairs(xs: list[tuple[str, Maybe[Item]]]) -> dict[str, Item | None]:
  return dict(xs)


@overload
def choose(x: Maybe[int]) -> int: ...
@overload
def choose(x: str) -> str: ...
def choose(x):
  return 0 if x is None else x
