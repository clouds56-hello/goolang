//! Keep the hardware model distinct from the backend target. An SM
//! version alone cannot identify a B200.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framework {
  Cpu,
  Cuda,
  Cann,
}

impl Framework {
  pub fn parse(value: &str) -> Result<Self, String> {
    match value {
      "cpu" => Ok(Self::Cpu),
      "cuda" => Ok(Self::Cuda),
      "cann" => Ok(Self::Cann),
      _ => Err(format!(
        "unknown tile framework `{value}`, expected cpu, cuda or cann"
      )),
    }
  }

  pub fn name(self) -> &'static str {
    match self {
      Self::Cpu => "cpu",
      Self::Cuda => "cuda",
      Self::Cann => "cann",
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
  A100,
  Rtx3080Ti,
  H100,
  H200,
  B100,
  B200,
}

impl Device {
  pub fn parse(value: &str) -> Result<Self, String> {
    use Device::*;
    [A100, Rtx3080Ti, H100, H200, B100, B200]
      .into_iter()
      .find(|p| p.name() == value)
      .ok_or_else(|| format!("unknown tile device `{value}`"))
  }

  pub fn name(self) -> &'static str {
    match self {
      Self::A100 => "a100",
      Self::Rtx3080Ti => "rtx_3080_ti",
      Self::H100 => "h100",
      Self::H200 => "h200",
      Self::B100 => "b100",
      Self::B200 => "b200",
    }
  }

  pub fn arch(self) -> &'static str {
    match self {
      Self::A100 => "sm_80",
      Self::Rtx3080Ti => "sm_86",
      Self::H100 | Self::H200 => "sm_90",
      Self::B100 | Self::B200 => "sm_100",
    }
  }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
  pub framework: Option<Framework>,
  pub device: Option<Device>,
  pub threads: Option<u16>,
}

impl Options {
  pub(crate) fn validate(self) -> Result<(), String> {
    if self.framework.is_some_and(|f| f != Framework::Cuda) {
      if let Some(device) = self.device {
        return Err(format!(
          "device `{}` requires framework `cuda`",
          device.name()
        ));
      }
      if self.threads.is_some() {
        return Err("only CUDA variants can set `threads`".into());
      }
    }
    Ok(())
  }

  pub(crate) fn key(self) -> &'static str {
    if let Some(device) = self.device {
      device.name()
    } else if let Some(framework) = self.framework {
      framework.name()
    } else {
      "default"
    }
  }
}
