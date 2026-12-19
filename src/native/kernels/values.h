// The CPU and device compilers see the same per-element conversions.
#ifdef __CUDA__
#define LANE static __attribute__((device, always_inline)) inline
#else
#define LANE static inline
#endif

LANE double kernel_literal(unsigned long long bits) {
  double value;
  __builtin_memcpy(&value, &bits, sizeof(value));
  return value;
}

LANE float load_bf16(unsigned short value) {
  unsigned bits = ((unsigned)value) << 16;
  float result;
  __builtin_memcpy(&result, &bits, sizeof(result));
  return result;
}

LANE unsigned short store_bf16(float value) {
  unsigned bits;
  __builtin_memcpy(&bits, &value, sizeof(bits));
  // Keep NaNs distinct from infinity even if all payload bits are low.
  if ((bits & 0x7fffffff) > 0x7f800000) return (bits >> 16) | 0x40;
  return (bits + 0x7fff + ((bits >> 16) & 1)) >> 16;
}
