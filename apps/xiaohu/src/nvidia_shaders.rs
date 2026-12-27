//! What of the shader translation is on by itself on an NVIDIA card: switches that are part of
//! every shader's key, so that the start, the preparing of shaders and the question whether they
//! are prepared have to say the same ([`apply`] in all of them).
//!
//! - `XIAOHU_USER_DATA_DENSE` with `XIAOHU_USER_TABLE_WORDS`: root constants without gaps, and in
//!   them the entries of tables a program reads at a fixed place: one read of memory less.
//! - `XIAOHU_MESH_FOLD`: a mesh group of 64 to 128 threads runs in one wave of 32.
//!
//! The picture is the same. They only fill in what is not set; `0` for one turns it off (and
//! shaders are prepared anew). Not under Wine, where they have not been tried.

use xiaohu_core::switch::{on_off, unquoted};

/// `false` turns the default of these two back.
const DENSE: bool = true;
/// `false` turns the default of this one back.
const FOLD: bool = false;

const DENSE_PARTS: [(&str, &str); 2] = [("XIAOHU_USER_DATA_DENSE", "1"), ("XIAOHU_USER_TABLE_WORDS", "1")];
const FOLD_PARTS: [(&str, &str); 1] = [("XIAOHU_MESH_FOLD", "1")];
/// Other ways to give programs their tables. On, they keep the places they were tried with.
const RIVALS: [&str; 2] = ["XIAOHU_DIRECT_BINDINGS", "XIAOHU_LIST_WORDS"];

fn plan(
    nvidia: bool,
    wine: bool,
    value: impl Fn(&str) -> Option<String>,
) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    let (mut set, mut kept) = (Vec::new(), Vec::new());
    if !nvidia || wine {
        return (set, kept);
    }
    let either = |name: &str| value(name).or_else(|| value(&name.replacen("XIAOHU_", "VICTORY_", 1)));
    let rival = RIVALS.iter().any(|name| either(name).is_some_and(|v| on_off(unquoted(v.trim())) != Some(false)));
    let mut take = |parts: &[(&'static str, &'static str)]| {
        let (new, old) = crate::few_cores_set::not_set(parts, |name| value(name).is_some());
        set.extend(new);
        kept.extend(old);
    };
    // (The second is nothing without the first: off by the player's word, both stay away.)
    let off = either(DENSE_PARTS[0].0).is_some_and(|v| on_off(unquoted(v.trim())) == Some(false));
    if DENSE && !rival && !off {
        take(&DENSE_PARTS);
    }
    if FOLD {
        take(&FOLD_PARTS);
    }
    (set, kept)
}

/// What [`apply`] did, for [`Applied::report`] once logging runs.
pub(crate) struct Applied {
    set: Vec<(&'static str, &'static str)>,
    kept: Vec<&'static str>,
}

/// Sets them where they belong. `None`: nothing to say.
///
/// # Safety
/// Must be called on the main thread before any other thread exists and before
/// anything reads the switches.
pub(crate) unsafe fn apply() -> Option<Applied> {
    let nvidia = xiaohu_gpu::dxgi::selected_adapter()
        .is_some_and(|card| card.vendor_id == xiaohu_gpu::hwrt_policy::NVIDIA_VENDOR_ID);
    let (set, kept) = plan(nvidia, xiaohu_gpu::on_wine(), crate::few_cores_set::value);
    // SAFETY: the caller's promise is `fill`'s.
    unsafe { crate::few_cores_set::fill(&set) };
    (!set.is_empty() || !kept.is_empty()).then_some(Applied { set, kept })
}

impl Applied {
    /// One line, so that a log says what a run was with.
    pub(crate) fn report(&self) {
        let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
        tracing::info!(set = %set, kept = ?self.kept, "shader translation: on by itself on an NVIDIA card");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(nvidia: bool, wine: bool, said: &[(&str, &str)]) -> Vec<&'static str> {
        plan(nvidia, wine, |name| said.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()))
            .0
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn only_on_nvidia_and_only_what_nobody_set() {
        let mut dense: Vec<&str> = if DENSE { DENSE_PARTS.iter().map(|p| p.0).collect() } else { Vec::new() };
        let fold: Vec<&str> = if FOLD { vec![FOLD_PARTS[0].0] } else { Vec::new() };
        assert_eq!(names(false, false, &[]), [""; 0]);
        assert_eq!(names(true, true, &[]), [""; 0], "Wine");
        assert_eq!(names(true, false, &[("XIAOHU_USER_DATA_DENSE", "0")]), fold);
        assert_eq!(names(true, false, &[("VICTORY_LIST_WORDS", "1")]), fold);
        assert_eq!(names(true, false, &[("XIAOHU_MESH_FOLD", "0")]), dense);
        dense.extend(&fold);
        assert_eq!(names(true, false, &[]), dense);
        assert_eq!(names(true, false, &[("XIAOHU_DIRECT_BINDINGS", "0")]), dense);
    }
}
