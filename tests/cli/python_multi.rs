use super::*;

const INPUT: &str = include_str!("../fixtures/python_multi.goo");
const CLIENT: &str = include_str!("../fixtures/python_multi.py");

#[test]
fn runtime_uses_the_original_values_on_both_hosts() {
  for host in python_types::hosts() {
    python_client(host, "multi_client", INPUT, CLIENT);
  }
}

#[test]
#[ignore = "requires NumPy"]
fn numpy_normalization_preserves_array_subclasses() {
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("## Dispatch on Python objects")
    .unwrap();
  let client = format!(
    r#"import sys
sys.path.insert(0, ".")
{}
class Array(np.ndarray):
  def __array_ufunc__(self, fn, method, *args, **kwargs):
    return (fn.__name__, any(x is special for x in args))

plain = [1, 2]
array = np.array([3, 4])
special = array.view(Array)
for a in (plain, array):
  for b in (plain, array):
    np.testing.assert_equal(arrays.add(a, b), np.add(a, b))
  assert arrays.add(a, special) == ("add", True)
  assert arrays.add(special, a) == ("add", True)
"#,
    rfc_sample(guide, "python")
  );
  for host in python_types::hosts() {
    python_client(host, "arrays", rfc_sample(guide, "rust"), &client);
  }
}

#[test]
#[ignore = "requires PyTorch"]
fn torch_parameter_uses_instance_checks_even_with_an_identical_class() {
  let (_, guide) = include_str!("../../rfcs/0307-multiple-dispatch.md")
    .split_once("### Python subclasses")
    .unwrap();
  let source = rfc_sample(guide, "rust");
  let client = format!(
    r#"import sys
sys.path.insert(0, ".")
{}

class OtherTensor(torch.Tensor):
  pass

for cls in (torch.Tensor, OtherTensor):
  a = torch.ones(2).as_subclass(cls)
  b = torch.nn.Parameter(a)
  if cls is OtherTensor:
    assert type(a) is type(b)
  for x in (a, b, a, b):
    expected = "parameter" if isinstance(x, torch.nn.Parameter) else "tensor"
    assert multi_torch.both(x) == (expected, expected)
"#,
    rfc_sample(guide, "python")
  );
  for host in python_types::hosts() {
    python_client(host, "multi_torch", source, &client);
  }
}
