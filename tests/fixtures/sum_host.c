#include <assert.h>
#include <math.h>
#include <stddef.h>
#include <stdint.h>

#define SUM(name) extern void goo_sum_##name( \
  uint64_t, uint64_t, void *, const void *const *, const double *)
#define VJP(name) extern void goo_vjp_##name( \
  uint64_t, const void *, uint64_t, void *const *, const void *const *, const double *)
SUM(sum_squares_f16);
SUM(sum_squares_bf16);
SUM(sum_squares_f32);
SUM(squared_distance_f64);
VJP(sum_squares_f16);
VJP(sum_squares_bf16);
VJP(squared_distance_f64);

int main(void) {
  goo_sum_sum_squares_f32(0, 5, NULL, NULL, NULL);
  float out[] = {7, -1, -1, 7};
  goo_sum_sum_squares_f32(2, 0, out + 1, NULL, NULL);
  assert(out[0] == 7 && out[3] == 7);
  assert(out[1] == 0 && !signbit(out[1]) && out[2] == 0 && !signbit(out[2]));

  float seeds[] = {0.5f, -0.25f};
  _Float16 half[] = {256, 1, 4, 6}, gh[4];
  goo_sum_sum_squares_f16(2, 2, out + 1, (const void *[]){half}, NULL);
  assert(out[0] == 7 && out[1] == 65537 && out[2] == 52 && out[3] == 7);
  goo_vjp_sum_squares_f16(4, seeds, 2, (void *[]){gh}, (const void *[]){half}, NULL);
  assert(gh[0] == 256 && gh[1] == 1 && gh[2] == -2 && gh[3] == -3);
  uint16_t bf[] = {0x4380, 0x3f80, 0x4080, 0x40c0}, gb[4];
  out[1] = out[2] = -1;
  goo_sum_sum_squares_bf16(2, 2, out + 1, (const void *[]){bf}, NULL);
  assert(out[0] == 7 && out[1] == 65537 && out[2] == 52 && out[3] == 7);
  goo_vjp_sum_squares_bf16(4, seeds, 2, (void *[]){gb}, (const void *[]){bf}, NULL);
  assert(gb[0] == bf[0] && gb[1] == bf[1] && gb[2] == 0xc000 && gb[3] == 0xc040);

  double x[] = {1, 2, 3, 1, 0, -2}, sums[2], dx[6], upstream[] = {3, -1};
  const void *args[] = {x, NULL, NULL};
  const double scalars[] = {0, 1, 0.5};
  goo_sum_squared_distance_f64(2, 3, sums, args, scalars);
  assert(sums[0] == 2.5 && sums[1] == 5);
  goo_vjp_squared_distance_f64(6, upstream, 3, (void *[]){dx, NULL, NULL}, args, scalars);
  assert(dx[0] == 0 && dx[1] == 3 && dx[2] == 6);
  assert(dx[3] == 0 && dx[4] == 1 && dx[5] == 3);
  return 0;
}
