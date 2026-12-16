"""Goolang IR to CPython AST. The Rust driver embeds this file at build time."""

import ast
import importlib.util
import json
import marshal
import sys

# These helpers become bytecode inside the output module. Close over builtins
# so a package can export a function named e.g. len without affecting the ABI.
RUNTIME = """
def _instantiate():
    import sys as _sys
    from builtins import (abs, len, str, bool, int, type, getattr, IndexError,
                          OverflowError, TypeError, AssertionError)

    def _wrap(n):
        return ((n + 2147483648) & 4294967295) - 2147483648

    def _div(a, b):
        if a == -2147483648 and b == -1:
            raise OverflowError('i32 division overflow')
        magnitude = abs(a) // abs(b)
        return -magnitude if (a < 0) != (b < 0) else magnitude

    def _rem(a, b):
        return -(abs(a) % abs(b)) if a < 0 else a % abs(b)

    def _get(xs, i):
        if i < 0 or i >= len(xs):
            raise IndexError('index out of bounds')
        return xs[i]

    def _write(s):
        stream = getattr(_sys.stdout, 'buffer', None)
        if stream is None:
            _sys.stdout.write(s)
        else:
            stream.write(s.encode('utf-8'))

    def _i32(n):
        if type(n) is not int:
            raise TypeError('expected i32')
        return _wrap(n)

    def _bool(b):
        if type(b) is not bool:
            raise TypeError('expected bool')
        return b

    def _str(s):
        if type(s) is not str:
            raise TypeError('expected str')
        return s
"""

ARITHMETIC = {
    "Add": ast.Add, "Sub": ast.Sub, "Mul": ast.Mult,
    "Shl": ast.LShift, "Shr": ast.RShift, "BitAnd": ast.BitAnd,
    "BitOr": ast.BitOr, "BitXor": ast.BitXor,
}
COMPARE = {
    "Eq": ast.Eq, "Ne": ast.NotEq, "Lt": ast.Lt,
    "Le": ast.LtE, "Gt": ast.Gt, "Ge": ast.GtE,
}
UNARY = {"Neg": ast.USub, "Not": ast.Not, "BitNot": ast.Invert}


def unpack(node):
    return (node, None) if isinstance(node, str) else next(iter(node.items()))


def name(value):
    return ast.Name(id=value, ctx=ast.Load())


def reg(index):
    return name(f"v{index}")


def call(callee, *args):
    if isinstance(callee, str):
        callee = name(callee)
    return ast.Call(func=callee, args=list(args), keywords=[])


def field(value, index):
    return ast.Subscript(value=reg(value), slice=ast.Constant(index), ctx=ast.Load())


def binary(op, left, right):
    if op in COMPARE:
        return ast.Compare(left=left, ops=[COMPARE[op]()], comparators=[right])
    if op in ("Div", "Rem"):
        return call("_div" if op == "Div" else "_rem", left, right)
    if op in ("Shl", "Shr"):
        right = ast.BinOp(left=right, op=ast.BitAnd(), right=ast.Constant(31))
    result = ast.BinOp(left=left, op=ARITHMETIC[op](), right=right)
    return call("_wrap", result) if op in ("Add", "Sub", "Mul", "Shl") else result


def expression(node):
    kind, arg = unpack(node)
    if kind in ("Unit", "Int", "Bool", "Str"):
        return ast.Constant(arg)
    if kind == "Copy":
        return reg(arg)
    if kind == "Unary":
        op, index = arg
        result = ast.UnaryOp(op=UNARY[op](), operand=reg(index))
        return call("_wrap", result) if op == "Neg" else result
    if kind == "Binary":
        op, lhs, rhs = arg
        return binary(op, reg(lhs), reg(rhs))
    if kind == "Call":
        index, args = arg
        return call(f"_f{index}", ast.Constant(None), *map(reg, args))
    if kind == "Closure":
        index, captures = arg
        return ast.Tuple(elts=[name(f"_f{index}"), *map(reg, captures)], ctx=ast.Load())
    if kind == "Invoke":
        closure, args = arg
        return call(field(closure, 0), reg(closure), *map(reg, args))
    if kind == "Pack":
        return ast.Tuple(elts=list(map(reg, arg)), ctx=ast.Load())
    if kind == "Field":
        return field(*arg)
    if kind == "ListWithCapacity":
        return ast.List(elts=[], ctx=ast.Load())
    if kind in ("Index", "StrIndex", "ReadScalar"):
        return call("_get", *map(reg, arg))
    if kind in ("Length", "StrLength"):
        return call("len", reg(arg))
    if kind == "Concat":
        return ast.BinOp(left=reg(arg[0]), op=ast.Add(), right=reg(arg[1]))
    if kind == "StrEqual":
        return binary("Eq", *map(reg, arg))
    if kind == "IntToStr":
        return call("str", reg(arg))
    raise ValueError(f"unknown operation {kind}")


def statement(node):
    kind, arg = unpack(node)
    if kind == "Set":
        dest, value = arg
        return ast.Assign(targets=[ast.Name(id=f"v{dest}", ctx=ast.Store())],
                          value=expression(value))
    if kind == "If":
        cond, yes, no = arg
        return ast.If(test=reg(cond), body=block(yes), orelse=block(no) if no else [])
    if kind == "Loop":
        return ast.While(test=ast.Constant(True), body=block(arg), orelse=[])
    if kind == "Break":
        return ast.Break()
    if kind == "Continue":
        return ast.Continue()
    if kind == "Return":
        return ast.Return(value=reg(arg))
    if kind == "Push":
        method = ast.Attribute(value=reg(arg[0]), attr="append", ctx=ast.Load())
        return ast.Expr(value=call(method, reg(arg[1])))
    if kind == "Write":
        return ast.Expr(value=call("_write", reg(arg)))
    if kind == "Trap":
        return ast.Raise(exc=call("AssertionError", ast.Constant(arg)), cause=None)
    raise ValueError(f"unknown instruction {kind}")


def block(code):
    return [statement(inst) for inst in code] or [ast.Pass()]


def loop_depth(code):
    depth = 0
    for inst in code:
        kind, arg = unpack(inst)
        if kind == "If":
            depth = max(depth, loop_depth(arg[1]), loop_depth(arg[2]))
        elif kind == "Loop":
            depth = max(depth, 1 + loop_depth(arg))
    return depth


def bounded_block(code):
    """Keep ordinary loops native. Flatten deeply nested loops into basic
    blocks when they would exhaust CPython's static block stack."""
    if loop_depth(code) < 20:
        return block(code)

    blocks = []

    def jump(label):
        return ast.Assign(targets=[ast.Name(id="pc", ctx=ast.Store())],
                          value=ast.Constant(label))

    def build(sequence, after, stop=None, restart=None):
        # Work backwards so forward destinations have known labels. A loop
        # header gets its label before its body, closing the backward edge.
        label = after
        pending = []

        def flush():
            nonlocal label
            if pending:
                blocks.append([*reversed(pending), jump(label), ast.Continue()])
                label = len(blocks) - 1
                pending.clear()

        for inst in reversed(sequence):
            kind, arg = unpack(inst)
            if kind not in ("Loop", "If", "Break", "Continue"):
                pending.append(statement(inst))
                continue
            flush()
            if kind == "Break":
                label = stop
            elif kind == "Continue":
                label = restart
            elif kind == "If":
                cond, yes, no = arg
                on_true = build(yes, label, stop, restart)
                on_false = build(no, label, stop, restart)
                branch = ast.If(test=reg(cond), body=[jump(on_true)], orelse=[jump(on_false)])
                blocks.append([branch, ast.Continue()])
                label = len(blocks) - 1
            else:
                header = len(blocks)
                blocks.append([])
                first = build(arg, header, label, header)
                blocks[header] = [jump(first), ast.Continue()]
                label = header
        flush()
        return label

    first = build(code, -1)
    dispatch = [ast.If(test=binary("Eq", name("pc"), ast.Constant(i)), body=body,
                       orelse=[]) for i, body in enumerate(blocks)]
    dispatch.append(ast.Break())
    return [jump(first), ast.While(test=ast.Constant(True), body=dispatch, orelse=[])]


def function(identifier, start, end, body):
    params = [ast.arg(arg=f"v{i}") for i in range(start, end)]
    args = ast.arguments(posonlyargs=[], args=params, vararg=None,
                         kwonlyargs=[], kw_defaults=[], kwarg=None, defaults=[])
    return ast.FunctionDef(name=identifier, args=args, body=body, decorator_list=[],
                           returns=None, type_comment=None, type_params=[])


def host_argument(index, ty):
    if ty in ("I32", "Bool", "Str"):
        return call("_" + ty.lower(), reg(index))
    return reg(index)


def lower(program):
    module = ast.parse(RUNTIME)
    factory = module.body[0]
    exports = {}
    for index, item in enumerate(program["functions"]):
        params = item["params"]
        end = len(params) + 1
        internal = f"_f{index}"
        factory.body.append(function(internal, 0, end, bounded_block(item["body"])))
        if item["public"] or index == program["entry"]:
            args = [host_argument(i, t) for i, t in enumerate(params, 1)]
            result = call(internal, ast.Constant(None), *args)
            wrapper = f"_public{index}"
            factory.body.append(function(wrapper, 1, end, [ast.Return(value=result)]))
            exports[item["name"]] = name(wrapper)
    factory.body.append(ast.Return(value=ast.Dict(
        keys=[ast.Constant(k) for k in exports], values=list(exports.values()))))
    module.body.extend(ast.parse("globals().update(_instantiate())").body)
    if program["entry"] is not None:
        module.body.extend(ast.parse("if __name__ == '__main__': main()").body)
    return ast.fix_missing_locations(module)


def main():
    if sys.implementation.name != "cpython":
        raise SystemExit("Goolang needs CPython for .pyc output")
    payload = sys.stdin.buffer.read()
    tree = lower(json.loads(payload))
    code = compile(tree, "<goolang>", "exec", dont_inherit=True, optimize=0)
    # PEP 552 unchecked hash-based header for sourceless loading.
    out = sys.stdout.buffer
    out.write(importlib.util.MAGIC_NUMBER)
    out.write((1).to_bytes(4, "little"))
    out.write(importlib.util.source_hash(payload))
    marshal.dump(code, out)


if __name__ == "__main__":
    main()
