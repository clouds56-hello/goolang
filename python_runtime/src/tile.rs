//! Reuse a validated CUDA launch on the current device. Only the Goo
//! adapter compiles, tunes or inserts entries. A miss returns None before
//! any launch, so unusual inputs still get the adapter's own diagnostics.

use pyo3::{
  exceptions::PyTypeError,
  intern,
  prelude::*,
  types::{PyDict, PyList, PyString, PyTuple},
};

#[pyfunction]
pub fn tile_cache_v1(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
  let state = PyDict::new(py);
  state.set_item("entries", PyDict::new(py))?;
  state.set_item("launch", wrap_pyfunction!(launch, py)?)?;
  Ok(state)
}

// Row kernels flatten the outer axes and may have a vector argument.
// Block kernels keep every logical size and noncontiguous input stride.
enum Layout<'py> {
  Rows {
    shape: Bound<'py, PyTuple>,
    rows: i64,
    width: i64,
  },
  Blocks {
    flags: Bound<'py, PyTuple>,
    shapes: Vec<Bound<'py, PyAny>>,
    strides: Vec<(usize, Bound<'py, PyAny>)>,
  },
}

impl<'py> Layout<'py> {
  fn new(
    x: &Bound<'py, PyAny>,
    tensor_count: usize,
    flags: Option<&Bound<'py, PyList>>,
  ) -> PyResult<Option<Self>> {
    if let Some(flags) = flags {
      return Ok(Some(Self::Blocks {
        flags: flags.to_tuple(),
        shapes: Vec::with_capacity(tensor_count),
        strides: Vec::new(),
      }));
    }
    let py = x.py();
    let shape = x.getattr(intern!(py, "shape"))?.cast_into::<PyTuple>()?;
    if shape.is_empty() {
      return Ok(None);
    }
    let width = shape.get_item(shape.len() - 1)?.extract::<i64>()?;
    let count = x.call_method0(intern!(py, "numel"))?.extract::<i64>()?;
    if width <= 0 || !(1..=i64::from(i32::MAX)).contains(&count) {
      return Ok(None);
    }
    Ok(Some(Self::Rows {
      shape,
      rows: count / width,
      width,
    }))
  }

  fn input(
    &mut self,
    mut data: Bound<'py, PyAny>,
    spec: &Bound<'py, PyAny>,
  ) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = data.py();
    let dims = data.getattr(intern!(py, "shape"))?;
    let contiguous = data
      .call_method0(intern!(py, "is_contiguous"))?
      .is_truthy()?;
    match self {
      Self::Rows { shape, rows, width } => {
        if !contiguous {
          return Ok(None);
        }
        if spec.eq(intern!(py, "vector"))? {
          if !dims.eq((*width,))? {
            return Ok(None);
          }
        } else {
          if !dims.eq(&*shape)? {
            return Ok(None);
          }
          if dims.len()? != 2 {
            data = data.call_method1(intern!(py, "view"), (*rows, *width))?;
          }
        }
      }
      Self::Blocks {
        shapes, strides, ..
      } => {
        if !contiguous {
          strides.push((shapes.len(), data.call_method0(intern!(py, "stride"))?));
        }
        shapes.push(dims);
      }
    }
    Ok(Some(data))
  }

  fn output(
    self,
    raw: Bound<'py, PyAny>,
    layout: &Bound<'py, PyAny>,
  ) -> PyResult<Bound<'py, PyAny>> {
    let py = raw.py();
    if let Self::Rows { shape, .. } = self
      && shape.len() != 2
    {
      let dims = if layout
        .get_item(intern!(py, "output"))?
        .eq(intern!(py, "rows"))?
      {
        shape.get_slice(0, shape.len() - 1)
      } else {
        shape
      };
      return raw.call_method1(intern!(py, "view"), (dims,));
    }
    Ok(raw)
  }

  // Match tile_run and block_run. A hit proves that all compile-time
  // limits, shared axes and spans were checked for this exact layout.
  fn lookup(
    &self,
    cache: &Bound<'py, PyDict>,
    key: &Bound<'py, PyAny>,
    device: &Bound<'py, PyAny>,
    storage: &Bound<'py, PyString>,
    aligned: bool,
  ) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = cache.py();
    match self {
      Self::Rows { rows, width, .. } => {
        cache.get_item((key, device, *rows, *width, storage, aligned))
      }
      Self::Blocks {
        shapes,
        strides,
        flags,
      } => {
        let sizes = PyTuple::new(py, shapes)?;
        let pitches = PyTuple::new(py, strides.iter().map(|(i, pitch)| (*i, pitch)))?;
        cache.get_item((key, device, sizes, storage, flags, aligned, pitches))
      }
    }
  }
}

#[pyfunction(signature = (torch, ad, cache, plan, inputs, scalars, flags = None, /))]
fn launch<'py>(
  torch: &Bound<'py, PyAny>,
  ad: &Bound<'py, PyAny>,
  cache: &Bound<'py, PyDict>,
  plan: &Bound<'py, PyAny>,
  inputs: &Bound<'py, PyList>,
  scalars: &Bound<'py, PyList>,
  flags: Option<&Bound<'py, PyList>>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
  let py = inputs.py();
  if cache.is_empty() {
    return Ok(None);
  }
  // Preserve subclass dispatch and all forward-mode AD diagnostics.
  let tensor = torch.getattr(intern!(py, "Tensor"))?;
  let anchor = plan.get_item(intern!(py, "anchor"))?.extract::<usize>()?;
  let x = inputs.get_item(anchor)?;
  if inputs.iter().any(|arg| !arg.get_type().is(&tensor))
    || !x.getattr(intern!(py, "is_cuda"))?.is_truthy()?
    || ad
      .getattr(intern!(py, "_current_level"))?
      .extract::<i64>()?
      >= 0
  {
    return Ok(None);
  }
  let device = x.getattr(intern!(py, "device"))?;
  let cuda = torch.getattr(intern!(py, "cuda"))?;
  let index = device.getattr(intern!(py, "index"))?;
  if !cuda
    .call_method0(intern!(py, "current_device"))?
    .eq(&index)?
  {
    return Ok(None);
  }
  let layout = plan.get_item(intern!(py, "layout"))?;
  let Some(mut order) = Layout::new(&x, inputs.len(), flags)? else {
    return Ok(None);
  };
  let specs = if flags.is_some() {
    layout.get_item(intern!(py, "tensors"))?
  } else {
    layout.get_item(intern!(py, "inputs"))?
  };
  let primary = x.getattr(intern!(py, "dtype"))?;
  let fp32 = torch.getattr(intern!(py, "float32"))?;
  let storage = if primary.is(&fp32) {
    intern!(py, "float32")
  } else if primary.is(&torch.getattr(intern!(py, "bfloat16"))?) {
    intern!(py, "bfloat16")
  } else if primary.is(&torch.getattr(intern!(py, "float16"))?) {
    intern!(py, "float16")
  } else {
    return Ok(None);
  };

  let strided = torch.getattr(intern!(py, "strided"))?;
  let mut aligned = true;
  let mut args = Vec::with_capacity(inputs.len() + scalars.len());
  for (i, mut data) in inputs.iter().enumerate() {
    let spec = specs.get_item(i)?;
    let single = flags.is_some() && spec.get_item(intern!(py, "f32"))?.is_truthy()?;
    let dtype = if single { &fp32 } else { &primary };
    if (i != anchor
      && (!data.getattr(intern!(py, "dtype"))?.is(dtype)
        || !data.getattr(intern!(py, "device"))?.eq(&device)?))
      || !data.getattr(intern!(py, "layout"))?.is(&strided)
      || data.call_method0(intern!(py, "is_neg"))?.is_truthy()?
    {
      return Ok(None);
    }
    if data.getattr(intern!(py, "requires_grad"))?.is_truthy()? {
      if torch
        .call_method0(intern!(py, "is_grad_enabled"))?
        .is_truthy()?
      {
        return Ok(None);
      }
      data = data.call_method0(intern!(py, "detach"))?;
    }
    if aligned
      && data
        .call_method0(intern!(py, "data_ptr"))?
        .extract::<u64>()?
        % 32
        != 0
    {
      aligned = false;
    }
    let Some(data) = order.input(data, &spec)? else {
      return Ok(None);
    };
    args.push(data);
  }
  let key = plan.get_item(intern!(py, "key"))?;
  let Some(entry) = order.lookup(cache, &key, &device, storage, aligned)? else {
    return Ok(None);
  };
  let stream = cuda.call_method1(intern!(py, "current_stream"), (&index,))?;
  for arg in &args {
    arg.call_method1(intern!(py, "record_stream"), (&stream,))?;
  }
  args.extend(scalars.iter());
  let raw = entry.get_item(0)?.call1(PyTuple::new(py, args)?)?;
  if raw.is_none() {
    return Err(PyTypeError::new_err("tile kernel returned no output"));
  }
  order.output(raw, &layout).map(Some)
}
