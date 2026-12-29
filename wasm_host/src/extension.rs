//! Private CPython bridge for Goo's existing Wasm export ABI. No Python
//! addresses, Python callbacks or WASI capabilities enter linear memory.

use super::{Layout, Signature};
use pyo3::{
  IntoPyObjectExt, PyTypeInfo,
  exceptions::{PyOverflowError, PyRuntimeError, PyTypeError},
  prelude::*,
  types::{PyBytes, PyComplex, PyDict, PyInt, PyList, PyString, PyTuple},
};
use std::{collections::BTreeMap, fmt::Display};
use wasmi::{Engine, Instance, Linker, Memory, Module, Store, TypedFunc, Val};

#[pymodule]
fn _goo_wasm(module: &Bound<'_, PyModule>) -> PyResult<()> {
  module.add_class::<Guest>()
}

fn failure(error: impl Display) -> PyErr {
  PyRuntimeError::new_err(format!("Goo Wasm: {error}"))
}

#[pyclass(module = "_goo_wasm", name = "Instance")]
struct Guest {
  module: Module,
  signatures: BTreeMap<String, Signature>,
  machine: Option<Machine>,
}

#[pymethods]
impl Guest {
  #[new]
  fn new(bytes: &[u8], signatures: &str) -> PyResult<Self> {
    let module = Module::new(&Engine::default(), bytes).map_err(failure)?;
    let signatures = serde_json::from_str(signatures).map_err(failure)?;
    let machine = Some(Machine::new(&module)?);
    Ok(Self {
      module,
      signatures,
      machine,
    })
  }

  fn __call__(&mut self, name: &str, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let signature = self
      .signatures
      .get(name)
      .ok_or_else(|| failure("unknown function"))?;
    if args.len() != signature.params.len() {
      return Err(PyTypeError::new_err("wrong Wasm argument count"));
    }
    // A trap can bypass Wasm stack and GC cleanup. Only reuse an instance
    // after the result is copied out and the whole call heap is reset.
    let mut machine = match self.machine.take() {
      Some(machine) => machine,
      None => Machine::new(&self.module)?,
    };
    let value = machine.call(name, args, signature)?;
    machine
      .reset
      .call(&mut machine.store, ())
      .map_err(failure)?;
    self.machine = Some(machine);
    Ok(value)
  }
}

struct Machine {
  store: Store<()>,
  instance: Instance,
  memory: Memory,
  alloc: TypedFunc<i32, i32>,
  reset: TypedFunc<(), ()>,
}

impl Machine {
  fn new(module: &Module) -> PyResult<Self> {
    let mut store = Store::new(module.engine(), ());
    let instance = Linker::new(module.engine())
      .instantiate_and_start(&mut store, module)
      .map_err(failure)?;
    let memory = instance
      .get_memory(&store, "memory")
      .ok_or_else(|| failure("missing memory"))?;
    let alloc = instance
      .get_typed_func(&store, "goo_alloc")
      .map_err(failure)?;
    let reset = instance
      .get_typed_func(&store, "goo_reset")
      .map_err(failure)?;
    Ok(Self {
      store,
      instance,
      memory,
      alloc,
      reset,
    })
  }

  fn call(
    &mut self,
    name: &str,
    args: &Bound<'_, PyTuple>,
    sig: &Signature,
  ) -> PyResult<Py<PyAny>> {
    let func = self
      .instance
      .get_func(&self.store, name)
      .ok_or_else(|| failure("missing export"))?;
    let mut inputs = Vec::with_capacity(args.len());
    for (layout, value) in sig.params.iter().zip(args.iter()) {
      inputs.push(match layout {
        Layout::Float => Val::F64(value.extract::<f64>()?.into()),
        _ => Val::I32(self.encode(layout, &value)?),
      });
    }
    let mut result = [Val::I32(0)];
    let count = usize::from(!matches!(sig.result, Layout::Unit));
    func
      .call(&mut self.store, &inputs, &mut result[..count])
      .map_err(failure)?;
    let py = args.py();
    match (&sig.result, &result[0]) {
      (Layout::Unit, _) => Ok(py.None()),
      (Layout::Float, Val::F64(v)) => f64::from(*v).into_py_any(py),
      (layout, Val::I32(word)) => self.decode(py, layout, *word),
      _ => Err(failure("unexpected return type")),
    }
  }

  fn copy(&mut self, header: Option<usize>, data: &[u8]) -> PyResult<i32> {
    let size = data.len() + 4 * usize::from(header.is_some());
    let size = i32::try_from(size).map_err(|_| PyOverflowError::new_err("Wasm input too large"))?;
    let ptr = self.alloc.call(&mut self.store, size).map_err(failure)?;
    let mut offset = ptr as u32 as usize;
    if let Some(len) = header {
      self
        .memory
        .write(&mut self.store, offset, &(len as u32).to_le_bytes())
        .map_err(failure)?;
      offset += 4;
    }
    self
      .memory
      .write(&mut self.store, offset, data)
      .map_err(failure)?;
    Ok(ptr)
  }

  // A nested float, unlike a top-level f64 parameter, occupies a pointer
  // slot. Lists have a word count and tuples have a statically known width.
  fn encode(&mut self, layout: &Layout, value: &Bound<'_, PyAny>) -> PyResult<i32> {
    match layout {
      Layout::Unit if value.is_none() => Ok(0),
      Layout::Unit => Err(PyTypeError::new_err("expected None")),
      Layout::Bool => Ok(i32::from(value.extract::<bool>()?)),
      Layout::I32 => value.extract(),
      Layout::Float => self.copy(None, &value.extract::<f64>()?.to_le_bytes()),
      Layout::Complex => {
        let z = value.cast::<PyComplex>()?;
        self.copy(
          None,
          &[z.real().to_le_bytes(), z.imag().to_le_bytes()].concat(),
        )
      }
      Layout::Str => {
        let s = value.cast::<PyString>()?.to_str()?;
        self.copy(Some(s.len()), s.as_bytes())
      }
      Layout::Bytes => {
        let bytes = value.cast::<PyBytes>()?.as_bytes();
        self.copy(Some(bytes.len()), bytes)
      }
      Layout::Int => {
        let n = value.cast::<PyInt>()?;
        let size = n.call_method0("bit_length")?.extract::<usize>()? / 8 + 1;
        let signed = signed(value.py())?;
        let bytes = n.call_method("to_bytes", (size, "little"), Some(&signed))?;
        let data = bytes.cast::<PyBytes>()?.as_bytes();
        self.copy(Some(data.len()), data)
      }
      Layout::List(item) => {
        let list = value.cast::<PyList>()?;
        let mut data = Vec::new();
        for element in list.iter() {
          data.extend(self.encode(item, &element)?.to_le_bytes());
        }
        self.copy(Some(data.len() / 4), &data)
      }
      Layout::Tuple(fields) => {
        let tuple = value.cast::<PyTuple>()?;
        if fields.len() != tuple.len() {
          return Err(PyTypeError::new_err("wrong tuple width"));
        }
        let mut data = Vec::new();
        for (field, element) in fields.iter().zip(tuple.iter()) {
          data.extend(self.encode(field, &element)?.to_le_bytes());
        }
        self.copy(None, &data)
      }
    }
  }

  fn decode(&self, py: Python<'_>, layout: &Layout, word: i32) -> PyResult<Py<PyAny>> {
    // Offsets and byte counts come from the guest. Check them against
    // linear memory before allocating a Python container or reading a slot.
    let memory = self.memory.data(&self.store);
    let read = |start: usize, size: usize| {
      memory
        .get(word as u32 as usize..)
        .and_then(|block| block.get(start..))
        .and_then(|tail| tail.get(..size))
        .ok_or_else(|| failure("invalid result in Wasm memory"))
    };
    let slot = |i| -> PyResult<i32> { Ok(i32::from_le_bytes(read(4 * i, 4)?.try_into().unwrap())) };
    let double =
      |start| -> PyResult<f64> { Ok(f64::from_le_bytes(read(start, 8)?.try_into().unwrap())) };
    match layout {
      Layout::Unit => Ok(py.None()),
      Layout::Bool => (word != 0).into_py_any(py),
      Layout::I32 => word.into_py_any(py),
      Layout::Float => double(0)?.into_py_any(py),
      Layout::Complex => Ok(
        PyComplex::from_doubles(py, double(0)?, double(8)?)
          .into_any()
          .unbind(),
      ),
      Layout::Str | Layout::Bytes | Layout::Int => {
        let data = read(4, slot(0)? as u32 as usize)?;
        if matches!(layout, Layout::Str) {
          return std::str::from_utf8(data).map_err(failure)?.into_py_any(py);
        }
        let bytes = PyBytes::new(py, data);
        if matches!(layout, Layout::Int) {
          let value = PyInt::type_object(py).call_method(
            "from_bytes",
            (bytes, "little"),
            Some(&signed(py)?),
          )?;
          Ok(value.unbind())
        } else {
          Ok(bytes.into_any().unbind())
        }
      }
      Layout::List(item) => {
        let len = slot(0)? as u32 as usize;
        read(4, len.saturating_mul(4))?;
        let list = PyList::empty(py);
        for i in 0..len {
          list.append(self.decode(py, item, slot(1 + i)?)?)?;
        }
        Ok(list.into_any().unbind())
      }
      Layout::Tuple(fields) => {
        let values: PyResult<Vec<_>> = fields
          .iter()
          .enumerate()
          .map(|(i, ty)| self.decode(py, ty, slot(i)?))
          .collect();
        Ok(PyTuple::new(py, values?)?.into_any().unbind())
      }
    }
  }
}

fn signed(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
  let args = PyDict::new(py);
  args.set_item("signed", true)?;
  Ok(args)
}
