#include <assert.h>
#include <stdint.h>
#include <stddef.h>

#define DECLARE(name) extern void goo_kernel_clipped_step_##name( \
  uint64_t, void *, const void *const *, const double *)
DECLARE(f16);
DECLARE(bf16);
DECLARE(f32);
DECLARE(f64);
extern double goo_fn_clipped_step(double, double, double);

int main(void) {
  assert(goo_fn_clipped_step(1, 2, 0.25) == 0.75);
  goo_kernel_clipped_step_f32(0, NULL, NULL, NULL);
  float x[259], y[259], out[259];
  for (int i = 0; i < 259; i++) {
    x[i] = i;
    y[i] = (i % 5) - 2;
    out[i] = -7;
  }
  double scalars[] = {0, 0, 0.25};
  const void *inputs[] = {x + 1, y + 1, NULL};
  goo_kernel_clipped_step_f32(257, out + 1, inputs, scalars);
  assert(out[0] == -7 && out[258] == -7);
  for (int i = 1; i <= 257; i++) {
    assert(out[i] == goo_fn_clipped_step(x[i], y[i], scalars[2]));
  }

  double g[] = {-1.5, 0.5, 2.0}, result[3];
  goo_kernel_clipped_step_f64(3, result, (const void *[]){NULL, g, NULL},
    (const double[]){1.0, 0.0, 0.25});
  assert(result[0] == 1.25 && result[1] == 0.875 && result[2] == 0.75);
  _Float16 w16[] = {1, 2}, g16[] = {-1.5, 0.5}, out16[2];
  goo_kernel_clipped_step_f16(2, out16, (const void *[]){w16, g16, NULL}, scalars);
  assert(out16[0] == 1.25 && out16[1] == 1.875);
  uint16_t wb[] = {0x3f80, 0x4000}, gb[] = {0xbfc0, 0x3f00}, outb[2];
  goo_kernel_clipped_step_bf16(2, outb, (const void *[]){wb, gb, NULL}, scalars);
  assert(outb[0] == 0x3fa0 && outb[1] == 0x3ff0);
  return 0;
}
