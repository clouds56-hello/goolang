// Each reduction uses a full warp. Transport a double in two 32-bit
// shuffles without converting its value to a narrower format.
LANE float shuffle_down(float value, unsigned distance) {
  return __nvvm_shfl_sync_down_f32(0xffffffffu, value, distance, 31);
}

LANE double shuffle_down(double value, unsigned distance) {
  int words[2];
  __builtin_memcpy(words, &value, sizeof(value));
  words[0] = __nvvm_shfl_sync_down_i32(0xffffffffu, words[0], distance, 31);
  words[1] = __nvvm_shfl_sync_down_i32(0xffffffffu, words[1], distance, 31);
  __builtin_memcpy(&value, words, sizeof(value));
  return value;
}
