
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

// Open nonblocking so a mistaken FIFO path cannot stall a batch job.
static int file_open(W path, int flags, int *fd, struct stat *info) {
  const W *raw = data(path);
  size_t size = raw[0];
  if (!size || memchr(raw + 1, 0, size)) return EINVAL;
  char *name = malloc(size + 1);
  if (!name) return ENOMEM;
  memcpy(name, raw + 1, size);
  name[size] = 0;
  *fd = open(name, flags | O_CLOEXEC | O_NONBLOCK, 0666);
  int error = *fd < 0 ? errno : 0;
  free(name);
  if (error) return error;
  if (fstat(*fd, info) < 0) error = errno;
  else if (S_ISDIR(info->st_mode)) error = EISDIR;
  else if (!S_ISREG(info->st_mode)) error = ENOTSUP;
  if (error) close(*fd);
  return error;
}

static W file_failure(int code) {
  return pack((const W[]){1, (W)code}, 2);
}

static W host_read_file(W path, W position, W count) {
  // Positive Goo integers use signed little-endian bytes. The largest
  // exact host offset is 53 bits and fits in seven bytes.
  const W *raw = data(position);
  const unsigned char *value = (const unsigned char *)(raw + 1);
  size_t width = raw[0];
  int32_t limit = (int32_t)count;
  if (limit < -1 || limit > GOO_FILE_LIMIT ||
      width > 7 || (width && (value[width - 1] & 128))) return file_failure(EINVAL);
  uint64_t offset = 0;
  for (size_t i = width; i > 0; --i) offset = (offset << 8) | value[i - 1];
  if (offset > 9007199254740991ull) return file_failure(EINVAL);

  int fd;
  struct stat info;
  int error = file_open(path, O_RDONLY, &fd, &info);
  if (error) return file_failure(error);
  off_t length = info.st_size > (off_t)offset ? info.st_size - (off_t)offset : 0;
  if (limit >= 0 && length > limit) length = limit;
  if (length > GOO_FILE_LIMIT) {
    close(fd);
    return file_failure(EFBIG);
  }
  W *root = gc_enter(1);
  root[0] = gc_atomic(4 + (W)length);
  W *bytes = data(root[0]);
  bytes[0] = (W)length;
  size_t used = 0;
  while (used < (size_t)length) {
    ssize_t n = pread(fd, (char *)(bytes + 1) + used, length - used, offset + used);
    if (n < 0 && errno == EINTR) continue;
    if (n <= 0) {
      error = n < 0 ? errno : EIO;
      break;
    }
    used += (size_t)n;
  }
  if (close(fd) < 0 && !error) error = errno;
  W result = error ? file_failure(error) : pack((const W[]){0, root[0]}, 2);
  gc_leave();
  return result;
}

static W host_write_file(W path, W contents, W append) {
  int fd;
  struct stat info;
  int flags = O_WRONLY | O_CREAT | (append ? O_APPEND : 0);
  int error = file_open(path, flags, &fd, &info);
  if (error) return error;
  if (!append && ftruncate(fd, 0) < 0) error = errno;
  const W *bytes = data(contents);
  size_t used = 0;
  while (!error && used < bytes[0]) {
    ssize_t n = write(fd, (const char *)(bytes + 1) + used, bytes[0] - used);
    if (n < 0 && errno == EINTR) continue;
    if (n <= 0) {
      error = n < 0 ? errno : EIO;
      break;
    }
    used += (size_t)n;
  }
  if (close(fd) < 0 && !error) error = errno;
  return (W)error;
}
