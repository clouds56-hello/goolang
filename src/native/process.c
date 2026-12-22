
// Only an executable's main supplies program arguments. Shared libraries,
// importable extensions and test dispatch start with no arguments.
static int process_argc;
static char **process_argv;

static W input_bytes(const char *text) {
  if (!text) return pack((const W[]){1, 0}, 2);
  W size = checked_size(strlen(text));
  W *root = gc_enter(1);
  root[0] = gc_atomic(checked_size(4ull + size));
  W *bytes = data(root[0]);
  bytes[0] = size;
  memcpy(bytes + 1, text, size);
  W option = pack((const W[]){0, root[0]}, 2);
  gc_leave();
  return option;
}

static W host_argument(W index) {
  if (process_argc <= 1 || index >= (W)(process_argc - 1)) return input_bytes(NULL);
  return input_bytes(process_argv[index + 1]);
}

static W host_environment(W key) {
  const W *raw = data(key);
  size_t size = raw[0];
  const char *name = (const char *)(raw + 1);
  if (!size || memchr(name, '=', size) || memchr(name, 0, size)) return input_bytes(NULL);
  char *terminated = malloc(size + 1);
  require(terminated != NULL, "cannot allocate environment name");
  memcpy(terminated, name, size);
  terminated[size] = 0;
  const char *value = getenv(terminated);
  free(terminated);
  return input_bytes(value);
}
