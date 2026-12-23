// Helpers for the Clang backend. Managed references are logical byte
// addresses. Never cast them to machine pointers. The Rust collector owns
// each block, and each caller keeps its operands rooted across allocation.
#ifdef GOO_WITH_PYTHON
#define PY_SSIZE_T_CLEAN
#include <Python.h>
#endif
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <math.h>

typedef uint32_t W;
extern W *gc_enter(W);
extern void gc_leave(void);
extern W gc_object(W);
extern W gc_atomic(W);
extern W gc_pin(W);
extern uint64_t gc_eval(W, W, W, W, int32_t);
extern W *goo_data(W);
extern W goo_size(W);
extern void goo_release(W);
extern W goo_collect(void);
extern void goo_reset(void);

#ifdef GOO_WITH_PYTHON
_Noreturn static void py_error(void);
#if defined(GOO_EXTENSION) || defined(GOO_CALLBACKS)
static _Thread_local struct CallScope *scope;
_Noreturn static void py_escape(void);
#endif
#ifdef GOO_CONTEXTS
static _Thread_local struct GooContext *active_context;
_Noreturn static void py_raise_context(void);
#endif
#ifndef GOO_EXTENSION
static int py_done(void);
#endif
#endif

#ifdef GOO_PORTABLE_CONTEXTS
#include <setjmp.h>
extern size_t gc_depth(void);
extern void gc_unwind(size_t);

// The register file lives in the GC frame. A transfer skips only
// generated frames, after the evaluator returned its failure code.
typedef struct GooContext {
  struct GooContext *outer;
  size_t depth;
  jmp_buf failure;
} GooContext;
static _Thread_local GooContext *active_context;
static _Thread_local W pending_kind;

static void enter_cleanup(GooContext *ctx) {
  ctx->outer = active_context;
  ctx->depth = gc_depth();
  active_context = ctx;
}

static W pop_context(void) {
  gc_unwind(active_context->depth);
  active_context = active_context->outer;
  return pending_kind;
}
#endif

_Noreturn static void trap(const char *reason) {
#ifdef GOO_EXTENSION
  PyErr_SetString(PyExc_RuntimeError, reason);
  py_error();
#else
#ifdef GOO_CALLBACKS
  if (scope) {
    PyErr_SetString(PyExc_RuntimeError, reason);
    py_error();
  }
#endif
#ifdef GOO_CONTEXTS
  if (active_context) {
    PyErr_SetString(PyExc_RuntimeError, reason);
    py_error();
  }
#endif
  fprintf(stderr, "Goo runtime error: %s\n", reason);
#ifdef GOO_WITH_PYTHON
  py_done();
#endif
  exit(1);
#endif
}

static const char *exception_message(W kind);
#ifdef GOO_WITH_PYTHON
static PyObject *exception_class(W kind);
#endif

_Noreturn static void fail(W kind, const char *reason) {
#ifdef GOO_WITH_PYTHON
  PyErr_SetString(exception_class(kind), reason);
  py_error();
#else
#ifdef GOO_PORTABLE_CONTEXTS
  if (active_context) {
    pending_kind = kind;
    longjmp(active_context->failure, 1);
  }
#endif
  trap(reason);
#endif
}

static inline void require(bool valid, const char *reason) {
  if (!valid) trap(reason);
}

static W *data(W ref) {
  W *words = goo_data(ref);
  require(words != NULL, "invalid managed reference");
  return words;
}

#define GOO_ALLOC_LIMIT (32767u * 65536u)

static W checked_size(uint64_t n) {
  require(n <= GOO_ALLOC_LIMIT, "allocation exceeds runtime limit");
  return (W)n;
}

static W eval(W code, W a, W b, W c, W d) {
  uint64_t result = gc_eval(code, a, b, c, (int32_t)d);
  if (!(result >> 32)) {
    W kind = (W)result;
#ifdef GOO_WITH_PYTHON
    if (kind == GOO_UnicodeDecodeError) {
      W *bytes = data(a);
      Py_XDECREF(PyUnicode_DecodeUTF8((const char *)(bytes + 1), bytes[0], "strict"));
      if (PyErr_Occurred()) py_error();
    }
#endif
    fail(kind, exception_message(kind));
  }
  return (W)result;
}

static W quotient(W x, W y) {
  int32_t a = (int32_t)x, b = (int32_t)y;
  if (!b) fail(GOO_ZeroDivisionError, "division by zero");
  if (a == INT32_MIN && b == -1) fail(GOO_OverflowError, "integer division overflow");
  return (W)(a / b);
}

static W integer_remainder(W x, W y) {
  int32_t a = (int32_t)x, b = (int32_t)y;
  if (!b) fail(GOO_ZeroDivisionError, "remainder by zero");
  return b == -1 ? 0 : (W)(a % b);
}

static W literal(const void *src, W size) {
  W ref = gc_atomic(size);
  memcpy(data(ref), src, size);
  return ref;
}

static W box_float(double value) {
  return literal(&value, sizeof value);
}

static double unbox_float(W ref) {
  double value;
  memcpy(&value, data(ref), sizeof value);
  return value;
}

static uint64_t bits(double x) {
  uint64_t b;
  memcpy(&b, &x, sizeof b);
  return b;
}

static double real(uint64_t b) {
  double x;
  memcpy(&x, &b, sizeof x);
  return x;
}

static double divide_real(double a, double b) {
  if (b == 0.0) fail(GOO_ZeroDivisionError, "division by zero");
  return a / b;
}

static W pack(const W *values, W count) {
  W size = checked_size(4ull * count);
  W ref = gc_object(size);
  if (size) memcpy(data(ref), values, size);
  return ref;
}

static W tuple_concat(W a, W b, W n, W m) {
  W out = gc_object(checked_size(4ull * (n + (uint64_t)m)));
  W *dst = data(out);
  memcpy(dst, data(a), 4ull * n);
  memcpy(dst + n, data(b), 4ull * m);
  return out;
}

static W tuple_index(W ref, W index, W width) {
  if (index >= width) fail(GOO_IndexError, "tuple index out of bounds");
  return data(ref)[index];
}

static W new_list(W capacity) {
  return gc_object(checked_size(4ull + 4ull * capacity));
}

static W list_item(W ref, W index) {
  W *words = data(ref);
  if (index >= words[0]) fail(GOO_IndexError, "list index out of bounds");
  return words[index + 1];
}

static void push(W list, W item) {
  W *words = data(list);
  require(words[0] < goo_size(list) / 4 - 1, "list capacity exceeded");
  ++words[0];
  words[words[0]] = item;
}

static W prefix(W ref, W extra, bool list) {
  W *src = data(ref);
  W width = list ? 4 : 1;
  W n = checked_size(4ull + width * (uint64_t)src[0]);
  W size = checked_size(n + width * (uint64_t)extra);
  W out = list ? gc_object(size) : gc_atomic(size);
  memcpy(data(out), src, n);
  return out;
}

static W grow(W ref, W item) {
  W n = data(ref)[0];
  if (n == goo_size(ref) / 4 - 1) ref = prefix(ref, n + 1, true);
  push(ref, item);
  return ref;
}

static W list_concat(W a, W b) {
  W *src = data(b);
  W out = prefix(a, src[0], true);
  W *dst = data(out);
  memcpy(dst + 1 + dst[0], src + 1, 4ull * src[0]);
  dst[0] += src[0];
  return out;
}

// Both tuple and list repetition copy an initialized prefix, doubling
// the number of populated words until only a partial copy remains.
static W repeat(W source, W width, W times, bool list) {
  W count = checked_size(4ull * width * times) / 4;
  W ref = list ? new_list(count) : gc_object(4 * count);
  W *dst = data(ref);
  if (list) *dst++ = count;
  if (count) {
    memcpy(dst, data(source) + list, 4ull * width);
    for (W n = width; n < count;) {
      W chunk = n < count - n ? n : count - n;
      memcpy(dst + n, dst, 4ull * chunk);
      n += chunk;
    }
  }
  return ref;
}

static W buffer(const void *src, W n) {
  W ref = gc_atomic(checked_size(4ull + n));
  W *dst = data(ref);
  dst[0] = n;
  if (n) memcpy(dst + 1, src, n);
  return ref;
}

static unsigned char *octets(W *base) {
  return (unsigned char *)(base + 1);
}

static W byte_at(W ref, W index) {
  W *src = data(ref);
  if (index >= src[0]) fail(GOO_IndexError, "byte index out of bounds");
  return octets(src)[index];
}

static unsigned char octet(W value) {
  if (value > 255) fail(GOO_ValueError, "byte out of range");
  return (unsigned char)value;
}

static void push_byte(W ref, W value) {
  W *dst = data(ref);
  require(dst[0] < goo_size(ref) - 4, "buffer capacity exceeded");
  octets(dst)[dst[0]++] = octet(value);
}

static W from_octets(W list) {
  W *src = data(list);
  W ref = gc_atomic(checked_size(4ull + src[0]));
  W *dst = data(ref);
  dst[0] = src[0];
  for (W i = 0; i < src[0]; i++) octets(dst)[i] = octet(src[i + 1]);
  return ref;
}

static void push_buffer(W ref, W other, bool view) {
  W *dst = data(ref), *src = data(other);
  W n = src[0], offset = 0;
  if (view) {
    offset = src[2];
    src = data(src[1]);
    require(offset <= src[0] && n <= src[0] - offset, "invalid view");
  }
  require(4ull + dst[0] + n <= goo_size(ref), "buffer capacity exceeded");
  memcpy(octets(dst) + dst[0], octets(src) + offset, n);
  dst[0] += n;
}

static W concat(W a, W b, bool view) {
  W out = prefix(a, data(b)[0], false);
  push_buffer(out, b, view);
  return out;
}

static bool text_equal(W a, W b) {
  W *x = data(a), *y = data(b);
  return x[0] == y[0] && memcmp(x + 1, y + 1, x[0]) == 0;
}

static W scalar_width(W *text, W at) {
  if (at >= text[0]) fail(GOO_IndexError, "string index out of bounds");
  unsigned char lead = octets(text)[at];
  W n = 1 + (lead >= 0xc0) + (lead >= 0xe0) + (lead >= 0xf0);
  require(n <= text[0] - at, "incomplete UTF-8 scalar");
  return n;
}

static W text_length(W ref) {
  W *text = data(ref);
  W count = 0;
  for (W i = 0; i < text[0]; i += scalar_width(text, i)) count++;
  return count;
}

static W previous(W *text, W at) {
  require(at > 0 && at <= text[0], "invalid string cursor");
  do {
    at--;
  } while (at && (octets(text)[at] & 0xc0) == 0x80);
  return at;
}

static W seek(W ref, W at, W from, W to) {
  W *text = data(ref);
  require(at <= text[0], "invalid string cursor");
  for (; from < to; from++) at += scalar_width(text, at);
  for (; from > to; from--) at = previous(text, at);
  return at;
}

static W scalar(W ref, W offset) {
  W *text = data(ref);
  W width = scalar_width(text, offset);
  return buffer(octets(text) + offset, width);
}

static W join_scalars(W separator, W source, W size) {
  W out = gc_atomic(checked_size(4ull + size));
  W *sep = data(separator), *text = data(source), *dst = data(out);
  for (W i = 0; i < text[0];) {
    W width = scalar_width(text, i);
    if (i) {
      require(sep[0] <= size - dst[0], "separator exceeds output");
      memcpy(octets(dst) + dst[0], sep + 1, sep[0]);
      dst[0] += sep[0];
    }
    require(width <= size - dst[0], "scalar exceeds output");
    memcpy(octets(dst) + dst[0], octets(text) + i, width);
    dst[0] += width;
    i += width;
  }
  return out;
}

static W decimal(W value) {
  char text[16];
  int n = snprintf(text, sizeof text, "%d", (int32_t)value);
  require(n >= 0 && (size_t)n < sizeof text, "cannot render integer");
  return buffer(text, (W)n);
}

static void write_text(W ref) {
  W *text = data(ref);
#ifdef GOO_WITH_PYTHON
  PyObject *value = PyUnicode_DecodeUTF8((char *)(text + 1), text[0], "strict");
  if (!value) py_error();
  int status = PyFile_WriteObject(value, PySys_GetObject("stdout"), Py_PRINT_RAW);
  Py_DECREF(value);
  if (status < 0) py_error();
#else
  require(fwrite(text + 1, 1, text[0], stdout) == text[0], "output failed");
#endif
}
