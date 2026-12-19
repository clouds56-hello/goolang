#include <assert.h>
#include <stdint.h>
#include <stddef.h>

#define DECLARE(name) extern void goo_vjp_gated_square_##name( \
  uint64_t, const void *, uint64_t, void *const *, const void *const *, const double *)
DECLARE(f16);
DECLARE(bf16);
DECLARE(f32);
DECLARE(f64);

int main(void) {
  goo_vjp_gated_square_f32(0, NULL, 1, NULL, NULL, NULL);

  // Nonuniform gradient, offset buffers and a guard on either side.
  float x[] = {-2, 0, 2, 3}, gain[] = {1, -1, 2, -3}, dy[] = {3, 4, 5, 6};
  float dx[6] = {7, 7, 7, 7, 7, 7}, dg[4];
  const double scalars[2] = {0, 0.5};
  goo_vjp_gated_square_f32(4, dy, 1, (void *[]){dx + 1, dg},
    (const void *[]){x, gain}, scalars);
  assert(dx[0] == 7 && dx[1] == 0 && dx[2] == 0);
  assert(dx[3] == 40 && dx[4] == -108 && dx[5] == 7);
  assert(dg[0] == 0 && dg[1] == 0 && dg[2] == 20 && dg[3] == 54);
  goo_vjp_gated_square_f32(4, dy, 2, (void *[]){dx, NULL},
    (const void *[]){x, NULL}, scalars);
  assert(dx[0] == 0 && dx[1] == 0 && dx[2] == 8 && dx[3] == 12);

  double a[] = {0, 2, -2, 3}, seed = 0.25, result[4];
  goo_vjp_gated_square_f64(4, &seed, 0, (void *[]){result, NULL},
    (const void *[]){a, NULL}, scalars);
  assert(result[0] == 0 && result[1] == 0.5 && result[2] == 0 && result[3] == 0.75);

  _Float16 half[] = {1, -2, 3}, gh[3], one = 1;
  goo_vjp_gated_square_f16(3, &one, 0, (void *[]){gh, NULL},
    (const void *[]){half, NULL}, scalars);
  assert(gh[0] == 1 && gh[1] == 0 && gh[2] == 3);
  uint16_t bf[] = {0x3f80, 0xc000, 0x4040}, gb[3], b = 0x3f80;
  goo_vjp_gated_square_bf16(3, &b, 0, (void *[]){gb, NULL},
    (const void *[]){bf, NULL}, scalars);
  assert(gb[0] == bf[0] && gb[1] == 0 && gb[2] == bf[2]);
  return 0;
}
