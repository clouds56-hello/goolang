//! Fuse the per-element contribution with a last-axis reduction.
//! The CPU mirrors the device warp's addition tree, including tails.
use super::*;

pub(super) fn entry(out: &mut String, id: usize, f: &Function, storage: Storage, device: bool) {
  let name = name(f, storage.format);
  let real = storage.real();
  let count = f.params.len();
  if device {
    write!(out, "extern \"C\" __attribute__((global)) void {name}(unsigned long long rows, unsigned long long width, {real} *__restrict__ dst").unwrap();
    storage.device_inputs(out, count, false);
    writeln!(out, ") {{
  unsigned long long thread = (unsigned long long)__nvvm_read_ptx_sreg_ctaid_x() * __nvvm_read_ptx_sreg_ntid_x() + __nvvm_read_ptx_sreg_tid_x();
  unsigned long long row = thread / 32;
  if (row >= rows) return;
  unsigned lane = thread % 32;
  {real} value = 0;
  for (unsigned long long col = lane; col < width; col += 32) {{
    unsigned long long i = row * width + col;").unwrap();
    let args = storage.arguments(out, count, "    ");
    writeln!(
      out,
      "    value += lane_{id}_{real}({args});
  }}
  for (unsigned d = 16; d; d >>= 1) value += shuffle_down(value, d);
  if (lane == 0) dst[row] = value;
}}"
    )
    .unwrap();
  } else {
    writeln!(out, "void {name}(uint64_t rows, uint64_t width, void *restrict output, const void *const *inputs, const double *scalars) {{
  if (!rows) return;
  {real} *dst = output;
  if (!width) {{
    for (uint64_t row = 0; row < rows; row++) dst[row] = 0;
    return;
  }}").unwrap();
    storage.host_inputs(out, count, false);
    writeln!(
      out,
      "  for (uint64_t row = 0; row < rows; row++) {{
    {real} sum[32] = {{0}};
    for (uint64_t start = 0; start < width; start += 32) {{
      unsigned size = width - start < 32 ? (unsigned)(width - start) : 32;
      for (unsigned lane = 0; lane < size; lane++) {{
        uint64_t i = row * width + start + lane;"
    )
    .unwrap();
    let args = storage.arguments(out, count, "        ");
    writeln!(
      out,
      "        sum[lane] += lane_{id}_{real}({args});
      }}
    }}
    for (unsigned d = 16; d; d >>= 1) {{
      for (unsigned lane = 0; lane < d; lane++) sum[lane] += sum[lane + d];
    }}
    dst[row] = sum[0];
  }}
}}"
    )
    .unwrap();
  }
}
