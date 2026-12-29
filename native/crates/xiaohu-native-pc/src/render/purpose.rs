//! What the card's time goes to, by the names the engine's programs have.
//!
//! A frame has some 900 kinds of work, most of them too short for a line of their own in the log, and together they are half of it ([`super::clock`]). But the
//! engine's compiler left each program's name in it, near its beginning (`CS_FinalGather_0_1_1_0_a1d0fa7d_Wrapped`), and the names say what they are for. So
//! the log adds all of them up by [`WORDS`]. That goes by the words alone and is right for most; what has none of them is "other", and the longest
//! programs of each are named beside it.
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// The name stands in the first so many bytes of a program. (Of 14,744 with a name the last one begins at byte 3,107.)
const HEAD: usize = 4096;
/// What the compiler puts behind each.
const TAIL: &str = "_Wrapped";
/// How names begin, by stage.
const STAGES: [&str; 5] = ["CS_", "PS_", "MS_", "VS_", "AS_"];

const OTHER: &str = "other";
const BEFORE: &str = "before drawing";
const THINGS: &str = "things";
const THROUGH: &str = "seen through";
const AFTER: &str = "after the picture";
const LIGHT: &str = "light";
const AROUND: &str = "light around";
const REFLECTIONS: &str = "reflections";
const SHADOWS: &str = "shadows";
const AIR: &str = "air and sky";
const WATER: &str = "water";
const INTERFACE: &str = "interface";
const UPSCALER: &str = "upscaler";
const OWN: &str = "our own";
const BUILDS: &str = "structures for rays";
const COPIES: &str = "copies";

/// The first line that has a word of a program's name says what it is for. (So their order counts: a glass that breaks is no matter of patches of water.)
const WORDS: [(&str, &[&str]); 13] = [
    (THINGS, &["Weathering", "Windshield", "Octa", "EntityMask", "entitymask", "PropFoliage"]),
    (THROUGH, &["Glass", "Vfx", "AlphaTransmission", "AlphTransmission", "AlphaPrepass", "Particle", "Sprite", "PreRender", "Refraction", "corona", "Oit", "Trail_"]),
    (INTERFACE, &["Bink", "GPSDraw", "Minimap", "MapBG", "MapFires", "FOW", "QrCode", "Reticule", "Rounded", "AreaDraw", "AreaPoly", "PhotoMode", "STUDIOSHOT"]),
    (AROUND, &["ScreenProbe", "Irradiance", "Primary_", "FinalGather", "BentCone", "AmbientMap", "AmbientCube", "SkyRadianceCache", "LightMixer", "ScreenSpaceRadiance", "PrefilterEnvMap", "SkyProbe", "Voxel"]),
    // (Only of dispatches: what is drawn with bones is a thing.)
    (BEFORE, &[
        "BatchCull", "Meshlet", "Skin", "InterpolateStrand", "Operation", "Technique", "Pose", "Collision", "Emit", "Decal", "TrailMap", "DefragHeap", "HitDetection", "Imposter", "DepthPyramid", "Blendshape", "Morphable", "Stretch",
        "Constraint", "Timestep", "Advect", "Projection", "GpuSorting", "Sparse", "Guides",
    ]),
    (AIR, &[
        "Raymarch", "Gather_Classified", "RayCoords", "Fog", "Cloud", "Sky", "Volumetric", "InscatteringVolume", "Atmosphere", "Scattering", "Transmittance", "AerialPerspective", "Density", "WindField", "GlobalWind", "Lightning", "Weather",
        "Rain", "FireVolume", "Diffusion",
    ]),
    (SHADOWS, &["Shadow", "Cascade", "ESMGaussian", "JumpFlood", "NormalCones", "DenoiseSpatial"]),
    (REFLECTIONS, &[
        "Reflect", "Mirror", "MIRROR_", "Raytrac", "RayPrePass", "RayBudget", "RayMiss", "RayBin", "RayTile", "RayCount", "VBuffer", "DeferredGather", "DeferredFallback", "TemporalResolve_", "TemporalResolve1", "TemporalResolve2",
        "TemporalResolveOpaque", "TemporalResolveAlpha", "TemporalResolveWater", "SpatialFilter", "ResolveGBuffer", "GatherAlpha", "ShaderBin", "Tiling_", "GlossChain", "SVGF", "PPR_", "ResolveScreenSpace", "DenoiseInfo",
    ]),
    (WATER, &["Water", "Ocean", "Foam", "Ripple", "SurfaceWave", "FFT", "Disturb", "BoatHull", "NearPlane", "FacingCount", "Patch", "Subdivision", "TileClassificationNeighborhood", "ClassifyTiles", "FillTile", "ClearTile"]),
    (AFTER, &[
        "Bloom", "SceneColor", "TAA", "TemporalAA", "LUT", "DOF", "CoC", "MotionBlur", "Lens", "Flare", "Ghost", "Glare", "Composite", "Luminance", "Exposure", "Histogram", "Gaussian", "PostFX", "PostFx", "Sharpen", "Upscale", "Disocclusion",
        "Vignette", "Distortion", "HDR", "Aberrative", "Autofocus", "Tonemap", "Mosaic", "FreezeFrame", "Dithering", "BilateralBlur", "HeatHaze", "TurbulentDisplace", "Overlay",
    ]),
    (LIGHT, &["Lighting", "PBR_MATERIAL", "Material", "SSS", "Light", "Hair", "Emissive"]),
    (THINGS, &["Deferred", "Textured", "GBuf", "Depth", "Transform", "Terrain", "Ped", "Stencil", "Cable", "Rope", "Mask", "Decoration", "Decal", "Imposter", "Trail", "Velocity", "Position", "Skin", "MinMax"]),
    (WATER, &["waterfoam", "watertopdownfoam", "Puddle", "puddle"]),
];

/// The names of the programs the engine made pipelines of so far (some have none: ""). They stay for good, as the programs do: about half a megabyte.
static NAMES: Mutex<Option<HashMap<u64, &'static str>>> = Mutex::new(None);

/// The engine makes a pipeline of this program.
pub(super) fn met(hash: u64, code: &[u8]) {
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    names.get_or_insert_default().entry(hash).or_insert_with(|| name(code).map_or("", |name| &*Box::leak(Box::<str>::from(name))));
}

/// The name in a program's code, without what its compiler added.
fn name(code: &[u8]) -> Option<&str> {
    let head = &code[..code.len().min(HEAD)];
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let begins = |i: usize| STAGES.iter().any(|s| head[i..].starts_with(s.as_bytes())) && (i == 0 || !is_word(head[i - 1]));
    (0..head.len()).filter(|&i| begins(i)).find_map(|i| {
        let word = head[i..].split(|&b| !is_word(b)).next()?;
        let name = std::str::from_utf8(word).ok()?.strip_suffix(TAIL)?;
        // (Eight digits of a sum of its source.)
        Some(match name.rsplit_once('_') {
            Some((name, sum)) if sum.len() == 8 && sum.bytes().all(|b| b.is_ascii_hexdigit()) => name,
            _ => name,
        })
    })
}

/// What a pipeline of these programs is called: by the first whose name says what it is for, else by the first that has one. ("": none has.)
pub(super) fn title(programs: impl IntoIterator<Item = Option<u64>>) -> &'static str {
    let names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(names) = names.as_ref() else { return "" };
    let all: Vec<&'static str> = programs.into_iter().flatten().filter_map(|hash| names.get(&hash).copied()).filter(|name| !name.is_empty()).collect();
    all.iter().find(|name| of_program(name) != OTHER).or(all.first()).copied().unwrap_or("")
}

/// What a program of this name is for.
pub(super) fn of_program(name: &str) -> &'static str {
    let dispatched = name.starts_with(STAGES[0]);
    WORDS.iter().find(|(what, words)| (dispatched || *what != BEFORE) && words.iter().any(|word| name.contains(word))).map_or(OTHER, |(what, _)| *what)
}

/// What work is for that the clock has under this name; and what of it that is, in short.
pub(super) fn of_work(name: &str) -> (&'static str, &str) {
    if let Some(part) = name.strip_prefix("our own: ") {
        let upscales = ["DLSS", "Ray Reconstruction", "FSR or XeSS", "sharpening"].contains(&part);
        return (if upscales { UPSCALER } else { OWN }, part);
    }
    if let Some(program) = name.split(' ').find(|word| STAGES.iter().any(|s| word.starts_with(s))) {
        return (of_program(program), program);
    }
    let what = match name {
        "lists of our own" => OWN,
        "structures for rays" => BUILDS,
        "copies" | "clears" | "back to the layouts between lists" | "rows for the title's processor" => COPIES,
        _ => OTHER,
    };
    (what, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_programs_name_is_found_in_its_code() {
        let code = |text: &str| [&b"DXBC\x01\x02 PSV0 xCS_no CS_THREADS\0"[..], text.as_bytes(), b"\0\x07rest"].concat();
        assert_eq!(name(&code("CS_FinalGather_0_1_1_0_a1d0fa7d_Wrapped")), Some("CS_FinalGather_0_1_1_0"));
        assert_eq!(name(&code("MS_VS_Transform_eb34a03f_Wrapped")), Some("MS_VS_Transform"));
        // Without a sum, and with what is none.
        assert_eq!([name(&code("PS_Blit_Wrapped")), name(&code("PS_Blit_Position_Wrapped"))], [Some("PS_Blit"), Some("PS_Blit_Position")]);
        assert_eq!([name(&code("nothing")), name(b""), name(b"CS"), name(b"CS_")], [None; 4]);
        // Too far in, and at the very end of what is looked at.
        let far = [vec![0; HEAD], code("CS_Copy_00000000_Wrapped")].concat();
        assert_eq!(name(&far), None);
        let cut = [vec![0; HEAD - 9], b"CS_Copy_00000000_Wrapped".to_vec()].concat();
        assert_eq!(name(&cut), None);
    }

    #[test]
    fn names_say_what_programs_are_for() {
        for (name, what) in [
            ("CS_FinalGather_0_1_1_0", AROUND),
            ("CS_ScreenProbes_TemporalResolve_ReflectiveCaustics", AROUND),
            ("CS_IrradianceCache_GenerateShadowTraceArgs", AROUND),
            ("CS_ShadowRenderTiledCascades", SHADOWS),
            ("CS_GenerateShadowMasks_Checkerboard_NoHair", SHADOWS),
            ("MS_VS_CascadeShadows_draw", SHADOWS),
            ("CS_RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar", REFLECTIONS),
            ("CS_RaytracingResolve", REFLECTIONS),
            ("CS_TemporalResolve2_Opaque_FrameStatistics", REFLECTIONS),
            ("PS_MirrorReflectionTextured_Eight", REFLECTIONS),
            ("CS_Gather_Classified_3", AIR),
            ("CS_GatherRaymarchedLocalLightsClassified16", AIR),
            ("CS_ApplyDiffusionInScattering_HeatHaze", AIR),
            ("CS_InverseFFT_X", WATER),
            ("CS_CalcPatchErrorHints5x5", WATER),
            ("PS_BreakableGlass_CrackEdge", THROUGH),
            ("CS_UpdateParticles", THROUGH),
            ("CS_PedStandardSkinning_8", BEFORE),
            ("CS_BatchCullMeshlets", BEFORE),
            ("CS_SiluOperation", BEFORE),
            ("MS_VS_TransformSkinD", THINGS),
            ("PS_DeferredTextured", THINGS),
            ("PS_TiledWeathering_WEATHERING_TILETYPE_ID_WET", THINGS),
            ("PS_PBR_MATERIAL_STANDARD_WETNESS", LIGHT),
            ("CS_GenerateMaterialMasks", LIGHT),
            ("CS_BloomDownsampleKaris", AFTER),
            ("CS_SceneColorTemporalResolveDualOutput", AFTER),
            ("PS_MinimapDraw", INTERFACE),
            ("PS_draw", OTHER),
        ] {
            assert_eq!(of_program(name), what, "{name}");
        }
    }

    #[test]
    fn work_is_told_apart_by_what_the_clock_calls_it() {
        for (name, what) in [
            ("cs=34fb51b8a0312e82 CS_ScreenProbes_TemporalResolve", (AROUND, "CS_ScreenProbes_TemporalResolve")),
            ("draws PS_DeferredTextured to [tex4:Target tex7:Depth]", (THINGS, "PS_DeferredTextured")),
            ("draws vs=0123456789abcdef PS_draw to []", (OTHER, "PS_draw")),
            ("draws to [tex4:Target]", (OTHER, "draws to [tex4:Target]")),
            ("our own: Ray Reconstruction", (UPSCALER, "Ray Reconstruction")),
            ("our own: guides", (OWN, "guides")),
            ("structures for rays", (BUILDS, "structures for rays")),
            ("copies", (COPIES, "copies")),
            ("cs=0123456789abcdef", (OTHER, "cs=0123456789abcdef")),
        ] {
            assert_eq!(of_work(name), what);
        }
    }

    #[test]
    fn a_pipeline_is_called_by_the_program_that_says_most() {
        let code = |name: &str| format!("DXBC\0{name}_00000000_Wrapped\0").into_bytes();
        let all = [(0xb15_0001, "PS_draw"), (0xb15_0002, "MS_VS_CascadeShadows_draw"), (0xb15_0003, "PS_shadow")];
        all.iter().for_each(|(hash, name)| met(*hash, &code(name)));
        met(0xb15_0004, b"no name");
        assert_eq!(title([None, Some(0xb15_0001), Some(0xb15_0002)]), "MS_VS_CascadeShadows_draw");
        assert_eq!(title([Some(0xb15_0004), Some(0xb15_0003), Some(0xb15_0001)]), "PS_shadow");
        assert_eq!([title([Some(0xb15_0004)]), title([Some(0xb15_0005)]), title([None])], [""; 3]);
        // The first name stays.
        met(0xb15_0001, &code("PS_another"));
        assert_eq!(title([Some(0xb15_0001)]), "PS_draw");
    }
}
