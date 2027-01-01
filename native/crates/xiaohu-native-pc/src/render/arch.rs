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

const PCI_VENDOR_NVIDIA: u32 = 0x10DE;

/// NVIDIA GPU tier for default DLSS Super Resolution model selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DlssTier {
    /// RTX 50 / Blackwell (native FP8).
    Blackwell,
    /// RTX 40 / Ada / L40 (native FP8).
    Ada,
    /// Desktop RTX 3070/3080/3090 and Ampere workstation RTX A* (FP16, no FP8).
    AmpereDesktop,
    /// RTX 3050/3060, RTX 2050, and RTX 30 Laptop/Mobile/Max-Q (no FP8, tighter power/VRAM).
    AmpereLight,
    /// RTX 20 / Quadro RTX / TITAN RTX (Turing, 1st-gen Tensor Cores, no FP8).
    Turing,
    /// Unknown or non-NVIDIA adapter.
    Other,
}

impl DlssTier {
    const fn to_u8(self) -> u8 {
        match self {
            DlssTier::Blackwell => 0,
            DlssTier::Ada => 1,
            DlssTier::AmpereDesktop => 2,
            DlssTier::AmpereLight => 3,
            DlssTier::Turing => 4,
            DlssTier::Other => 5,
        }
    }

    const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(DlssTier::Blackwell),
            1 => Some(DlssTier::Ada),
            2 => Some(DlssTier::AmpereDesktop),
            3 => Some(DlssTier::AmpereLight),
            4 => Some(DlssTier::Turing),
            5 => Some(DlssTier::Other),
            _ => None,
        }
    }
}

static DLSS_TIER: AtomicU8 = AtomicU8::new(ARCH_UNSET);

fn is_ampere_light(vendor_id: u32, device_id: u32, upper: &str) -> bool {
    let light_name = upper.contains("LAPTOP")
        || upper.contains("MOBILE")
        || upper.contains("MAX-Q")
        || upper.contains("RTX 3050")
        || upper.contains("RTX 3060")
        || upper.contains("RTX 2050");
    // GA104 Mobile + RTX 3060 Ti GDDR6X + GA106/GA107; excludes 0x24B0..=0x24B5 (desktop RTX A4000).
    let light_id = vendor_id == PCI_VENDOR_NVIDIA
        && matches!(device_id, 0x249C..=0x24AF | 0x24B6..=0x24DF | 0x2500..=0x25FF);
    light_name || light_id
}

pub(super) fn classify_dlss_tier(vendor_id: u32, device_id: u32, description: &str) -> DlssTier {
    if vendor_id != 0 && vendor_id != PCI_VENDOR_NVIDIA {
        return DlssTier::Other;
    }
    let upper = description.to_ascii_uppercase();
    // Hardware PCI IDs for Turing and Ampere come before "RTX 40"/"RTX 50" name checks so
    // Quadro RTX 4000/5000 (0x1EB1/0x1EB0) or RTX 2050 (0x25AD) cannot be misclassified by name.
    if vendor_id == PCI_VENDOR_NVIDIA {
        if matches!(device_id, 0x1E00..=0x1F9F | 0x2180..=0x21FF) {
            return DlssTier::Turing;
        }
        if matches!(device_id, 0x2200..=0x223F | 0x2400..=0x25FF) {
            return if is_ampere_light(vendor_id, device_id, &upper) {
                DlssTier::AmpereLight
            } else {
                DlssTier::AmpereDesktop
            };
        }
    }
    let has_ada = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "ADA");
    if has_ada || upper.contains("L40") || (upper.contains("RTX 40") && !upper.contains("QUADRO")) {
        return DlssTier::Ada;
    }
    if (upper.contains("RTX 50") && !upper.contains("QUADRO")) || upper.contains("BLACKWELL") {
        return DlssTier::Blackwell;
    }
    let turing_name = (upper.contains("RTX 20") && !upper.contains("RTX 2050"))
        || upper.contains("GTX 16")
        || upper.contains("QUADRO RTX")
        || upper.contains("TITAN RTX");
    if turing_name {
        return DlssTier::Turing;
    }
    let ampere_name = upper.contains("RTX 30") || upper.contains("RTX 2050") || upper.contains("RTX A");
    if ampere_name {
        return if is_ampere_light(vendor_id, device_id, &upper) {
            DlssTier::AmpereLight
        } else {
            DlssTier::AmpereDesktop
        };
    }
    DlssTier::Other
}

/// By its name alone: an RTX 40 or 50, or one of the same make for work.
pub(super) fn is_rtx_40_or_50(name: &str) -> bool {
    matches!(classify_dlss_tier(0, 0, name), DlssTier::Ada | DlssTier::Blackwell)
}

/// By its name alone: an RTX 40, or one of the same make for work.
pub(super) fn is_rtx_40(name: &str) -> bool {
    matches!(classify_dlss_tier(0, 0, name), DlssTier::Ada)
}

/// By its name alone: an RTX 30, or one of the same make for work.
pub(super) fn is_rtx_30(name: &str) -> bool {
    matches!(classify_dlss_tier(0, 0, name), DlssTier::AmpereDesktop | DlssTier::AmpereLight)
}

#[cfg(test)]
#[test]
fn an_rtx_30_is_known_by_its_name() {
    assert!(["NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 3090 Ti"].iter().all(|name| is_rtx_30(name)));
    assert!(["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 5070", "NVIDIA GeForce RTX 2080 Ti", "AMD Radeon RX 7900 XT", ""].iter().all(|name| !is_rtx_30(name)));
}

#[cfg(test)]
#[test]
fn an_rtx_40_is_known_by_its_name() {
    assert!(["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 4090 Laptop GPU", "NVIDIA RTX 4000 SFF Ada Generation"].iter().all(|name| is_rtx_40(name)));
    assert!(["NVIDIA GeForce RTX 5070", "NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 2070", "AMD Radeon RX 7900 XT"].iter().all(|name| !is_rtx_40(name)));
}

/// By its name alone, an RTX 20 or 30 or one of the same make for work: whether it is about as fast as an RTX 4070 (RTX 3080 and up, not a laptop's), and
/// the DLSS model for it. K takes 0.8 to 1.6 ms more than E at 1920x1080 on the smaller ones and the RTX 20 (NVIDIA's own table).
pub(super) fn older_rtx(name: &str) -> Option<(bool, &'static str)> {
    let upper = name.to_ascii_uppercase();
    // (Those for work with the chips of an RTX 3060 or 3050. By whole words: "A400" is in "A4000", too.)
    let small = upper.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| matches!(word, "A2000" | "A1000" | "A500" | "A400"));
    match classify_dlss_tier(0, 0, name) {
        DlssTier::AmpereDesktop if small => Some((false, "e")),
        DlssTier::AmpereDesktop => Some((["RTX 3080", "RTX 3090"].iter().any(|fast| upper.contains(fast)), "k")),
        DlssTier::AmpereLight => Some((false, "e")),
        // (A GTX 16 is of the same make, without DLSS and rays.)
        DlssTier::Turing if upper.contains("RTX") => Some((false, "e")),
        _ => None,
    }
}

/// By its name alone: one of NVIDIA's cards that reads textures at about half an RTX 4070's rate, so that many samples on slanted surfaces cost it about twice as
/// much: GTX 16, RTX 2060 and 2070, RTX 3050 and 3060, the RTX 30 of laptops, RTX 4050, 4060 and 5050. (Reckoned from the cards' sizes and clocks; none of
/// them was measured.)
pub(super) fn reads_slowly(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let has = |words: &[&str]| words.iter().any(|word| upper.contains(word));
    match classify_dlss_tier(0, 0, name) {
        DlssTier::Turing => has(&["GTX 16", "RTX 2060", "RTX 2070"]),
        DlssTier::AmpereLight => true,
        DlssTier::Ada => has(&["RTX 4050", "RTX 4060"]) && !has(&["4060 TI"]),
        DlssTier::Blackwell => has(&["RTX 5050"]),
        DlssTier::AmpereDesktop | DlssTier::Other => false,
    }
}

#[cfg(test)]
#[test]
fn cards_that_read_textures_slowly_are_known_by_name() {
    let slow = ["GTX 1660 Ti", "RTX 2060", "RTX 2070 SUPER", "RTX 3050", "RTX 3060 Ti", "RTX 3080 Laptop GPU", "RTX 4060", "RTX 4060 Laptop GPU", "RTX 5050"];
    let others = ["RTX 2080 Ti", "RTX 3070", "RTX 3080", "RTX 4060 Ti", "RTX 4070", "RTX 5060", "RTX 5090", "GT 1030"];
    assert!(slow.iter().all(|name| reads_slowly(&format!("NVIDIA GeForce {name}"))));
    assert!(!others.iter().any(|name| reads_slowly(&format!("NVIDIA GeForce {name}"))));
    assert!(!reads_slowly("AMD Radeon RX 6600") && !reads_slowly("Quadro RTX 6000") && !reads_slowly(""));
}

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
    let name = String::from_utf16_lossy(&desc.Description[..end]);
    let kind = if desc.VendorId == PCI_VENDOR_NVIDIA { classify_adapter_description(&name) } else { Arch::Other };
    ARCH.store(kind.to_u8(), Ordering::Release);
    let tier = classify_dlss_tier(desc.VendorId, desc.DeviceId, &name);
    DLSS_TIER.store(tier.to_u8(), Ordering::Release);
}

pub(super) fn arch() -> Arch {
    Arch::from_u8(ARCH.load(Ordering::Acquire)).unwrap_or(Arch::Other)
}

pub(super) fn dlss_tier() -> DlssTier {
    DlssTier::from_u8(DLSS_TIER.load(Ordering::Acquire)).unwrap_or(DlssTier::Other)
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

    #[test]
    fn an_older_rtx_is_known_by_its_name() {
        for (name, is) in [
            ("NVIDIA GeForce RTX 3080", (true, "k")),
            ("NVIDIA GeForce RTX 3090 Ti", (true, "k")),
            ("NVIDIA GeForce RTX 3070 Ti", (false, "k")),
            ("NVIDIA RTX A4000", (false, "k")),
            ("NVIDIA RTX A2000 12GB", (false, "e")),
            ("NVIDIA RTX A400", (false, "e")),
            ("NVIDIA GeForce RTX 3060 Ti", (false, "e")),
            ("NVIDIA GeForce RTX 3080 Laptop GPU", (false, "e")),
            ("NVIDIA GeForce RTX 2080 Ti", (false, "e")),
            ("NVIDIA TITAN RTX", (false, "e")),
            ("Quadro RTX 4000", (false, "e")),
        ] {
            assert_eq!(older_rtx(name), Some(is), "{name}");
        }
        for name in ["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 5060 Ti", "NVIDIA GeForce GTX 1660 Ti", "NVIDIA GeForce GTX 1080 Ti", "AMD Radeon RX 6800 XT", "Intel(R) Arc(TM) B580 Graphics", ""] {
            assert_eq!(older_rtx(name), None, "{name}");
        }
    }

    #[test]
    fn dlss_tier_splits_turing_ampere_light_ampere_desktop_ada_and_blackwell() {
        let nv = PCI_VENDOR_NVIDIA;
        assert_eq!(classify_dlss_tier(nv, 0x2B85, "NVIDIA GeForce RTX 5090"), DlssTier::Blackwell);
        assert_eq!(classify_dlss_tier(nv, 0x2BB1, "NVIDIA RTX PRO 6000 Blackwell"), DlssTier::Blackwell);
        assert_eq!(classify_dlss_tier(nv, 0x2786, "NVIDIA GeForce RTX 4070"), DlssTier::Ada);
        assert_eq!(classify_dlss_tier(nv, 0x28E0, "NVIDIA GeForce RTX 4060 Laptop GPU"), DlssTier::Ada);
        assert_eq!(classify_dlss_tier(nv, 0x28B0, "NVIDIA RTX 2000 Ada Generation"), DlssTier::Ada);
        assert_eq!(classify_dlss_tier(nv, 0x27B0, "NVIDIA RTX 3000 Ada Generation"), DlssTier::Ada);
        assert_eq!(classify_dlss_tier(nv, 0x26B2, "NVIDIA RTX 5000 Ada Generation"), DlssTier::Ada);
        assert_eq!(classify_dlss_tier(nv, 0x2206, "NVIDIA GeForce RTX 3080"), DlssTier::AmpereDesktop);
        assert_eq!(classify_dlss_tier(nv, 0x2484, "NVIDIA GeForce RTX 3070"), DlssTier::AmpereDesktop);
        assert_eq!(classify_dlss_tier(nv, 0x2231, "NVIDIA RTX A5000"), DlssTier::AmpereDesktop);
        assert_eq!(classify_dlss_tier(nv, 0x24B0, "NVIDIA RTX A4000"), DlssTier::AmpereDesktop);
        assert_eq!(classify_dlss_tier(nv, 0x24B7, "NVIDIA RTX A4000 Laptop GPU"), DlssTier::AmpereLight);
        assert_eq!(classify_dlss_tier(nv, 0x2489, "NVIDIA GeForce RTX 3060 Ti"), DlssTier::AmpereLight);
        assert_eq!(classify_dlss_tier(nv, 0x2504, "NVIDIA GeForce RTX 3060"), DlssTier::AmpereLight);
        assert_eq!(classify_dlss_tier(nv, 0x2507, "NVIDIA GeForce RTX 3050"), DlssTier::AmpereLight);
        assert_eq!(classify_dlss_tier(nv, 0x249D, "NVIDIA GeForce RTX 3070 Laptop GPU"), DlssTier::AmpereLight);
        assert_eq!(classify_dlss_tier(nv, 0x25AD, "NVIDIA GeForce RTX 2050"), DlssTier::AmpereLight);
        assert_eq!(classify_dlss_tier(nv, 0x1F08, "NVIDIA GeForce RTX 2060"), DlssTier::Turing);
        assert_eq!(classify_dlss_tier(nv, 0x1E07, "NVIDIA GeForce RTX 2080 Ti"), DlssTier::Turing);
        assert_eq!(classify_dlss_tier(nv, 0x1EB1, "Quadro RTX 4000"), DlssTier::Turing);
        assert_eq!(classify_dlss_tier(nv, 0x1EB1, "NVIDIA RTX 4000"), DlssTier::Turing);
        assert_eq!(classify_dlss_tier(nv, 0x1EB0, "NVIDIA RTX 5000"), DlssTier::Turing);
        assert_eq!(classify_dlss_tier(nv, 0x1E02, "NVIDIA TITAN RTX"), DlssTier::Turing);
        assert_eq!(classify_dlss_tier(nv, 0x3000, "NVIDIA GeForce RTX 6090"), DlssTier::Other);
        assert_eq!(classify_dlss_tier(0x1002, 0x744C, "AMD Radeon RX 7900 XTX"), DlssTier::Other);
        assert_eq!(classify_dlss_tier(0x8086, 0xE20B, "Intel(R) Arc(TM) B580 Graphics"), DlssTier::Other);
    }
}
