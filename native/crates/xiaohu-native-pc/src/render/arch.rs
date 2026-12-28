//! Which series the card is of, by its name: it has a say in what is told of frame generation, and in who makes the pictures.
use std::sync::atomic::{AtomicU8, Ordering};

/// NVIDIA GPU architecture class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Arch {
    Blackwell,
    Ada,
    AmpereTuring,
    Other,
}

impl Arch {
    const fn to_u8(self) -> u8 {
        match self {
            Arch::Blackwell => 0,
            Arch::Ada => 1,
            Arch::AmpereTuring => 2,
            Arch::Other => 3,
        }
    }

    const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Arch::Blackwell),
            1 => Some(Arch::Ada),
            2 => Some(Arch::AmpereTuring),
            3 => Some(Arch::Other),
            _ => None,
        }
    }
}

const ARCH_UNSET: u8 = u8::MAX;
static ARCH: AtomicU8 = AtomicU8::new(ARCH_UNSET);

pub(super) fn classify_adapter_description(description: &str) -> Arch {
    let upper = description.to_ascii_uppercase();
    let has_ada = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "ADA");
    if has_ada || upper.contains("L40") || (upper.contains("RTX 40") && !upper.contains("QUADRO")) {
        Arch::Ada
    } else if (upper.contains("RTX 50") && !upper.contains("QUADRO")) || upper.contains("BLACKWELL") {
        Arch::Blackwell
    } else if upper.contains("RTX 30")
        || upper.contains("RTX 20")
        || upper.contains("RTX A")
        || upper.contains("QUADRO RTX")
        || upper.contains("TITAN RTX")
    {
        Arch::AmpereTuring
    } else {
        Arch::Other
    }
}

/// The card the game runs on.
pub(super) fn card_is(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
    // SAFETY: a live device, and what the factory answers for its card.
    let desc = unsafe {
        CreateDXGIFactory1::<IDXGIFactory4>().and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid())).and_then(|card| card.GetDesc1())
    };
    let Ok(desc) = desc else { return };
    let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
    let kind = if desc.VendorId == 0x10DE { classify_adapter_description(&String::from_utf16_lossy(&desc.Description[..end])) } else { Arch::Other };
    ARCH.store(kind.to_u8(), Ordering::Release);
}

pub(super) fn arch() -> Arch {
    Arch::from_u8(ARCH.load(Ordering::Acquire)).unwrap_or(Arch::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_architecture_classification() {
        assert_eq!(classify_adapter_description("NVIDIA GeForce RTX 5090"), Arch::Blackwell);
        assert_eq!(classify_adapter_description("nvidia geforce rtx 5070 ti"), Arch::Blackwell);
        assert_eq!(classify_adapter_description("NVIDIA RTX PRO 6000 Blackwell"), Arch::Blackwell);
        assert_eq!(classify_adapter_description("NVIDIA GeForce RTX 4090"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA GeForce RTX 4060 Laptop GPU"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA RTX 5000 Ada Generation"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA RTX 6000 Ada"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA RTX 2000 Ada Generation"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA L40S"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA L40"), Arch::Ada);
        assert_eq!(classify_adapter_description("NVIDIA GeForce RTX 3080"), Arch::AmpereTuring);
        assert_eq!(classify_adapter_description("NVIDIA GeForce RTX 2080 Ti"), Arch::AmpereTuring);
        assert_eq!(classify_adapter_description("NVIDIA RTX A5000"), Arch::AmpereTuring);
        assert_eq!(classify_adapter_description("Quadro RTX 4000"), Arch::AmpereTuring);
        assert_eq!(classify_adapter_description("Quadro RTX 6000"), Arch::AmpereTuring);
        assert_eq!(classify_adapter_description("NVIDIA TITAN RTX"), Arch::AmpereTuring);
        assert_eq!(classify_adapter_description("AMD Radeon RX 7900 XTX"), Arch::Other);
        assert_eq!(classify_adapter_description("Microsoft Basic Display Adapter"), Arch::Other);
    }
}
