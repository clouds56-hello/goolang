"""Inline annotations for the Python side of iterable calls."""

from collections.abc import Iterable as Rows
from typing import Iterable, Self, TypedDict, overload


class Batch(TypedDict):
  count: int
  label: str


class Stream:
  batches: Rows[Batch]

  def __init__(self, batches):
    self.batches = batches

  def more(self) -> Iterable[Self]:
    yield self


class Child(Stream):
  name: str = "child"


class Other:
  pass


def generated(rows) -> "Rows[tuple[str, Batch]]":
  for row in rows:
    yield row["label"], row


def echo(ns: Iterable[int]) -> Rows[int]:
  return ns


def total(ns: Rows[int] | None) -> int:
  if ns is None:
    return -1
  return sum(ns)


def names(names: Iterable[str]) -> str:
  return "".join(names)


def combined(groups: list[Rows[int]], labels: dict[str, Rows[str]]) -> str:
  return f"{sum(map(sum, groups))} {''.join(labels['key'])}"


def mutable(rows) -> Iterable[list[int]]:
  yield from rows


def unknown(rows) -> "Rows[Missing]":
  return rows


def wrong() -> Rows[int]:
  return 1


@overload
def select(items: Rows[int]) -> int: ...


@overload
def select(items: Rows[str]) -> str: ...


def select(items):
  return next(iter(items))
