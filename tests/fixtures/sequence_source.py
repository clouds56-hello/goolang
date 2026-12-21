"""Provide both module annotations and live Python objects for the sequence reader."""

from collections.abc import Sequence as Rows
from typing import Any, Sequence, overload


class Holder:
  values: Rows[int]

  def __init__(self, values):
    self.values = values

  def current(self) -> "Sequence[int]":
    return self.values


def mirror(data: Sequence[int]) -> Rows[int]:
  return data


def incoming(make) -> Rows[int]:
  return make()


def anything(data: Rows[Any]) -> Sequence[Any]:
  return data


def snapshots(data) -> Sequence[list[int]]:
  return data


def names(data) -> str | Sequence[str]:
  return data


def count(data: Rows[int]) -> int:
  return len(data)


def lengths(groups: list[Sequence[int]]) -> int:
  return sum(len(group) for group in groups)


@overload
def choose(data: Sequence[int]) -> int: ...
@overload
def choose(data: Rows[str]) -> str: ...
def choose(data):
  return data[0]
