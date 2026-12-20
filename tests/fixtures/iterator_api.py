"""Python producers for the typed iteration clients."""

from collections.abc import Iterator as Cursor
from typing import Iterator, Self

events = []


class Entry:
  value: int

  def __init__(self, value):
    self.value = value


class Table:
  def __init__(self, stream):
    self.stream = stream

  def __getattribute__(self, name):
    if name == "__iter__":
      raise AssertionError("Python should select its iterator using the type")
    return super().__getattribute__(name)

  def __iter__(self) -> Iterator[str]:
    events.append("iter")
    return self.stream

  def __getitem__(self, key: str) -> Entry:
    return Entry(len(key))

  def __len__(self):
    raise AssertionError("no length query")


class Parent:
  def __iter__(self) -> Iterator[Self]:
    yield self


class Child(Parent):
  label = "ok"


def pairs(data) -> "Cursor[tuple[str, Entry]]":
  for name, value in data:
    yield name, value


def numbers(n: int) -> Iterator[int]:
  yield from range(n)


def rows(row) -> Cursor[list[int]]:
  yield row


def uncertain(values) -> int:
  yield from values


def echo(rows: Iterator[int]) -> Iterator[int]:
  return rows


def wrong() -> Iterator[str]:
  return ["a"]
