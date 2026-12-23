#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

extern int32_t goo_const_LIMIT(void);
extern int32_t goo_fn_add(int32_t, int32_t);
extern double goo_fn_twice(double);
extern double goo_fn_recover(int32_t, double);
extern uint32_t goo_fn_echo_error(uint32_t);
extern bool goo_fn_negate(bool);
extern bool goo_fn_has_inputs(void);
extern uint32_t goo_fn_describe(int32_t);
extern uint32_t goo_fn_bump(uint32_t);
extern int32_t goo_fn___goo_636166c3a9(void);
extern uint32_t goo_alloc(uint32_t);
extern uint32_t *goo_data(uint32_t);
extern uint32_t goo_size(uint32_t);
extern uint32_t goo_collect(void);
extern uint32_t goo_live(void);
extern void goo_release(uint32_t);
extern void goo_reset(void);

int main(void) {
  assert(goo_const_LIMIT() == 42);
  assert(goo_fn_add(INT32_MAX, 1) == INT32_MIN);
  assert(goo_fn_twice(3.25) == 6.5);
  assert(goo_fn_negate(false));
  assert(goo_fn_has_inputs());
  assert(goo_fn___goo_636166c3a9() == 5);
  assert(goo_fn_echo_error(1) == 1);

  for (int i = 0; i < 16; ++i) {
    assert(goo_fn_recover(64, 0.0) == 42.0);
    assert(goo_fn_recover(4, 2.0) == 10.5);
    goo_collect();
    assert(goo_live() == 0);
  }

  uint32_t name = goo_fn_describe(42);
  uint32_t xs = goo_alloc(12);
  memcpy(goo_data(xs), (uint32_t[]){2, 3, 4}, 12);
  uint32_t ys = goo_fn_bump(xs);
  goo_collect();
  assert(goo_size(name) >= 11 && goo_data(name)[0] == 7);
  assert(!memcmp(goo_data(name) + 1, "item 42", 7));
  assert(!memcmp(goo_data(ys), (uint32_t[]){2, 4, 5}, 12));
  goo_release(name);
  goo_release(ys);
  goo_collect();
  assert(!goo_data(name) && !goo_data(ys));
  assert(goo_live() == 1);
  goo_reset();
  assert(goo_live() == 0);
  return 0;
}
