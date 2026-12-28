// These helper calls never pass a Goo handle to the library. A list of
// handles expands to a temporary array of pointers or unboxed doubles.
typedef struct NativeText {
  const uint8_t *bytes;
  size_t size;
} NativeText;
typedef void (*NativeRelease)(void *);
extern W gc_resource(void *, W, NativeRelease);
extern void *gc_resource_value(W, W);

static void *native_object(W handle, W tag) {
  void *ptr = gc_resource_value(handle, tag);
  require(ptr != NULL, "invalid native object");
  return ptr;
}

static W native_hold(void *ptr, W tag, NativeRelease release) {
  if (!ptr) fail(GOO_RuntimeError, "native constructor returned NULL");
  return gc_resource(ptr, tag, release);
}

static W native_text(NativeText text) {
  require(text.bytes || !text.size, "missing native text");
  return buffer(text.bytes, checked_size(text.size));
}

static void *native_arguments(W count, size_t stride) {
  void *ptr = calloc(count ? count : 1, stride);
  require(ptr != NULL, "native argument list too large");
  return ptr;
}

static double *native_floats(W handle) {
  W *words = data(handle);
  double *floats = native_arguments(words[0], sizeof(double));
  for (W i = 0; i < words[0]; i++) floats[i] = unbox_float(words[i + 1]);
  return floats;
}

static NativeText *native_texts(W handle) {
  W *words = data(handle);
  NativeText *texts = native_arguments(words[0], sizeof(NativeText));
  for (W i = 0; i < words[0]; i++) {
    W *text = data(words[i + 1]);
    texts[i] = (NativeText){ octets(text), text[0] };
  }
  return texts;
}

static void **native_objects(W handle, W tag) {
  W *words = data(handle);
  void **objects = native_arguments(words[0], sizeof(void *));
  for (W i = 0; i < words[0]; i++) objects[i] = native_object(words[i + 1], tag);
  return objects;
}

// Keep these codes independent of the evaluator's internal class numbers.
static void native_status(int32_t status) {
  if (!status) return;
  W kind;
  switch (status) {
    case 1: kind = GOO_ValueError; break;
    case 2: kind = GOO_IndexError; break;
    case 3: kind = GOO_KeyError; break;
    case 4: kind = GOO_TypeError; break;
    case 5: kind = GOO_OverflowError; break;
    case 6: kind = GOO_NotImplementedError; break;
    default: kind = GOO_RuntimeError;
  }
  fail(kind, exception_message(kind));
}
