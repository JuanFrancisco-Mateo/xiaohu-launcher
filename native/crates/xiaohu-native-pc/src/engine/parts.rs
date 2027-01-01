//! What is done to give a frame less of the processor's work, part by part, and how one run tells what each is worth.
//!
//! Every part has a switch of its own (`1`, `0`). Without a word it goes by itself where it says so: everywhere, where the game has few processors
//! ([`few`]), or nowhere until somebody has measured it.
//!
//! Most of them can be held off and let go again while the game runs: whoever does such a thing asks [`Part::works`] first, and is right in either form.
//! `XIAOHU_NATIVE_PC_PARTS=<part>[,<part>...][:<frames>]` has up to eleven of them do so in one run, for so many frames at a time (60). That puts them in
//! place too, whatever they do by themselves. No two go together: the turns are the rows of a Plackett-Burman table for twelve runs, each followed by its
//! opposite, so every part is on for half of the frames, and what the game does meanwhile falls on both halves alike. The log says how much shorter the frames
//! are with each, and how sure that is. `nothing` is a part that does nothing: what comes out for it is what the run cannot tell.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// When a part is there without a word of the player's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum When {
    Always,
    /// Where this process may use twelve processors or fewer (slow ones counted), and not on Wine (`xiaohu_native_core::few::twelve_or_fewer`).
    WithFew,
    /// Under Wine with four threads or fewer (`few::four_threads`), where the workers do not sleep at once by themselves.
    FourOnWine,
    /// With `XIAOHU_NATIVE_FEW_CORES_SET=1` where there are few cores, all of one kind (`few::set`), else nowhere.
    InTheSet,
    Never,
}

/// So many processors or fewer are few: six cores with two threads each.
const FEW: usize = 12;

/// Whether the game has few fast processors, by the PC or by what it is held to. (Beside slow cores the frame's threads are as short of the fast ones. How many
/// threads there are goes by all of them.)
pub(crate) fn few() -> bool {
    static FEWER: OnceLock<bool> = OnceLock::new();
    *FEWER.get_or_init(|| xiaohu_native_core::processors::fast() <= FEW)
}

pub(crate) struct Part {
    word: &'static str,
    switch: &'static str,
    when: When,
    there: AtomicBool,
    held: AtomicBool,
    asked: OnceLock<bool>,
}

impl Part {
    const fn new(word: &'static str, switch: &'static str, when: When) -> Part {
        Part { word, switch, when, there: AtomicBool::new(false), held: AtomicBool::new(false), asked: OnceLock::new() }
    }

    /// Whether it is to be put in place: asked once, by whoever does that.
    pub(crate) fn wanted(&self) -> bool {
        let by_itself = || match self.when {
            When::Always => true,
            When::WithFew => xiaohu_native_core::few::twelve_or_fewer(),
            When::FourOnWine => xiaohu_native_core::few::on_wine() && xiaohu_native_core::few::four_threads(),
            When::InTheSet => xiaohu_native_core::few::set(),
            When::Never => false,
        };
        let said = std::env::var_os(self.switch).is_some().then(|| xiaohu_native_core::switch::on(self.switch));
        let named = rt_faster(self.switch)
            || rt_off_look(self.switch)
            || rayless_light(self.switch)
            || xiaohu_native_core::switch::less_work(self.switch)
            || crate::render::faster_rays::asks(self.switch);
        said.unwrap_or_else(|| takes_turns(self.word) || named || by_itself())
    }

    /// It is in place, and says so.
    pub(crate) fn is_there(&self, what: &str) {
        self.there.store(true, Relaxed);
        tracing::info!("the engine: {what} ({}=0: not)", self.switch);
    }

    /// It is left out: the engine's code is not what it should be, or something else is missing.
    pub(crate) fn is_not(&self, why: &str) {
        tracing::warn!("the engine: without what {} stands for: {why}", self.switch);
    }

    /// Whether it does what it is for just now. (Only for one that is in place.)
    #[inline]
    pub(crate) fn works(&self) -> bool {
        !self.held.load(Relaxed)
    }

    /// Whether it is on just now, for one that is no more than a question in code of our own: with nothing to put in place it is there when somebody asks.
    #[inline]
    pub(crate) fn on(&self) -> bool {
        *self.asked.get_or_init(|| {
            let wanted = self.wanted();
            self.there.store(wanted, Relaxed);
            tracing::info!("the engine: {}: {} ({})", self.word, if wanted { "on" } else { "off" }, self.switch);
            wanted
        }) && self.works()
    }

    /// Whether it is held off now and then in this run.
    pub(crate) fn turns(&self) -> bool {
        takes_turns(self.word)
    }

    /// Whether it was put in place.
    #[inline]
    pub(crate) fn is_in_place(&self) -> bool {
        self.there.load(Relaxed)
    }
}

/// Without ray tracing the scene for the rays rests ([`super::ray_scene`]).
pub(crate) static RAY_REST: Part = Part::new("ray_rest", "XIAOHU_NATIVE_PC_RAY_REST", When::Always);
/// Without it, what shades the hits of rays is not recorded, for there are none (`render/light.rs`, `HITS`). Not by itself until a run has shown the same
/// pictures.
pub(crate) static HITS_REST: Part = Part::new("hits_rest", "XIAOHU_NATIVE_PC_HITS_REST", When::Never);
/// Without it, our own light around is worked out once for four pixels at one depth (`render/estimate.rs`). Not by itself until somebody has compared the
/// pictures.
pub(crate) static ESTIMATE_SHARED: Part = Part::new("estimate_shared", "XIAOHU_NATIVE_ESTIMATE_SHARED", When::Never);
/// Without it, what the screen does not show is reflected as the light around, where it else is black (`render/estimate.rs`, `over_misses`). Not by itself
/// until somebody has compared the pictures.
pub(crate) static REFLECT_ROOM: Part = Part::new("reflect_room", "XIAOHU_NATIVE_REFLECT_ROOM", When::Never);
/// Without it and without ray tracing, windows reflect nothing at all, for the program that writes their reflections is not recorded (`render/light.rs`,
/// `GLASS`). Not by itself until somebody has compared the pictures.
pub(crate) static GLASS_SEES: Part = Part::new("glass_sees", "XIAOHU_NATIVE_GLASS_SEES", When::Never);
/// With it and without ray tracing, the light around a surface goes by what is near it, less by the mean of the whole picture, and creases have no shade of ours
/// (`render/estimate.rs`, `contrasts`). Not by itself until somebody has compared the pictures.
pub(crate) static ROOM_CONTRAST: Part = Part::new("room_contrast", "XIAOHU_NATIVE_ROOM_CONTRAST", When::Never);
/// With it and without ray tracing, paint, floors and windows reflect the sky where it reaches them and the light around in rooms, where they else reflect
/// nothing (`render/estimate.rs`, `tells_the_sky`); it brings [`SKY_LIGHT`] with it. With [`REFLECT_ROOM`] beside it no opaque surface reflects less than half of the light
/// around where the sky does not reach. Not by itself until somebody has compared the pictures.
pub(crate) static REFLECT_SKY: Part = Part::new("reflect_sky", "XIAOHU_NATIVE_REFLECT_SKY", When::Never);
/// With it and without ray tracing, shade under the open sky keeps the sky's light, which our own light around does not know, and rooms are lit as with
/// [`ROOM_CONTRAST`] (`render/estimate.rs`, `keeps_the_sky`). Not by itself until somebody has compared the pictures.
pub(crate) static SKY_LIGHT: Part = Part::new("sky_light", "XIAOHU_NATIVE_SKY_LIGHT", When::Never);
/// With it, where [`SKY_LIGHT`] or [`REFLECT_SKY`] runs: under a roof, a bridge or a house on stilts the sky's light and its reflection are held down, by how
/// much of the sky above a place the picture shows to be covered (`render/estimate.rs`, `guards_the_sky`; `sky_cover` in `shaders/estimate_open.hlsl`). Not by
/// itself until somebody has compared the pictures.
pub(crate) static SKY_GUARD: Part = Part::new("sky_guard", "XIAOHU_NATIVE_SKY_GUARD", When::Never);
/// Without ray tracing, doors and people in rooms do not reflect a sky that is not there (`render/estimate.rs`, `hold_shine`): the engine's probes have its light
/// at some places in a house, and those glowed. By itself, for it mends a fault; under the open sky it changes nothing.
pub(crate) static ROOM_SHINE: Part = Part::new("room_shine", "XIAOHU_NATIVE_ROOM_SHINE", When::Always);
/// Without it, what the air scatters is held to the light around before the lamps' light is added, so that light stays whole (`render/estimate.rs`,
/// `hold_air`). Not by itself until somebody has compared the pictures.
pub(crate) static AIR_LAMPS: Part = Part::new("air_lamps", "XIAOHU_NATIVE_AIR_LAMPS", When::Never);
/// With it, what rays can hit is fetched before the engine goes through it ([`super::ray_ahead`]).
pub(crate) static RAY_AHEAD: Part = Part::new("ray_ahead", "XIAOHU_NATIVE_PC_RAY_AHEAD", When::InTheSet);
/// With it, a walk of our own gathers what rays can hit, ahead of itself and with a helper ([`super::ray_gather`]). By itself:
/// 25 million calls gathered the same, and the job took 3.3 ms in place of 4.2.
pub(crate) static RAY_GATHER: Part = Part::new("ray_gather", "XIAOHU_NATIVE_PC_RAY_GATHER", When::Always);
/// A worker that is not asleep yet is woken without the system ([`super::bedside`]). Meant for few processors; not by itself until a run has shown it.
pub(crate) static WAKES: Part = Part::new("wakes", "XIAOHU_NATIVE_PC_WAKES", When::Never);
/// Fewer workers look on for a job before they sleep, by how many fast processors there are ([`super::jobs`]). By itself under Wine with four threads or fewer
/// alone, where all thirteen that look on keep the engine's own loader of the world waiting: elsewhere workers sleep at once with twelve usable processors or
/// fewer (`XIAOHU_NATIVE_PC_JOB_SLEEP_SMALL=0` restores looking on).
pub(crate) static FEW_LOOK: Part = Part::new("few_look", "XIAOHU_NATIVE_PC_FEW_LOOK", When::FourOnWine);
/// With twelve processors or fewer, no more of the engine's workers are awake at once than have room beside the other threads (`engine/jobs/few_awake.rs`).
/// Not by itself until a run has shown it.
pub(crate) static FEW_AWAKE: Part = Part::new("few_awake", "XIAOHU_NATIVE_PC_FEW_AWAKE", When::Never);
/// Above twelve processors the engine's workers look on for a job only while processors are free, and sleep at once while they are full
/// (`engine/jobs/look_free.rs`). Not by itself until a run has shown it.
pub(crate) static LOOK_FREE: Part = Part::new("look_free", "XIAOHU_NATIVE_PC_LOOK_FREE", When::Never);
/// A worker that looks for a job rests between two looks and leaves its core to the other thread on it ([`super::jobs`]). Not by itself until a run has shown it.
pub(crate) static LOOK_RESTS: Part = Part::new("look_rests", "XIAOHU_NATIVE_PC_LOOK_RESTS", When::Never);
/// Beside slow cores, whoever records a long job does so on a fast one ([`super::order`], `system/cores.rs`). Not by itself until a run on such a processor
/// has shown it.
pub(crate) static FAST_CORES: Part = Part::new("fast_cores", "XIAOHU_NATIVE_PC_FAST_CORES", When::Never);
/// While other programs leave no processor free, whoever records a short job goes before them too ([`super::order`], `render/meanwhile.rs`): else its thread stands ready
/// for as long as Windows lets them go on, and the frame takes twice as long. Only where short jobs do not go first all the time. Not by itself until a run
/// beside such a program has shown it.
pub(crate) static FULL_PC: Part = Part::new("full_pc", "XIAOHU_NATIVE_PC_FULL_PC", When::Never);
/// Whoever records the lighting has a core for itself where that is a frame's last job ([`super::own_core`]). Not by itself until a run on a full processor has
/// shown it.
pub(crate) static OWN_CORE: Part = Part::new("own_core", "XIAOHU_NATIVE_PC_OWN_CORE", When::Never);
/// The world's own jobs (things, people, cars and what is to be loaded for them) come to the same end in fewer steps ([`super::fast_sim`], without what makes
/// anything move less often). Not by itself until a run with few processors has shown it. How such work is cut into pieces stays ours while it is held off.
pub(crate) static WORLD_JOBS: Part = Part::new("world_jobs", "XIAOHU_NATIVE_PC_WORLD_JOBS", When::InTheSet);
/// People and cars that are far away or out of sight move less often than the title would have them ([`super::fast_sim`], its gentle rates;
/// `XIAOHU_NATIVE_FAR_RATES=2` goes further). A player's choice, never by itself: one can see it. Held off, everything moves at the title's own rate, as in a
/// mission, and at once at the lower one behind that; people fall asleep only 24 frames later, so its turns should be long
/// (`XIAOHU_NATIVE_PC_PARTS=far_rates,nothing:300`). Not this part where `XIAOHU_NATIVE_FAST_SIM=1` has brought the rates.
pub(crate) static FAR_RATES: Part = Part::new("far_rates", "XIAOHU_NATIVE_FAR_RATES", When::Never);
/// Two threads the frame waits for keep their processor ([`super::one_shot`]). On by itself with twelve usable processors or fewer, not on Wine.
pub(crate) static KEEP_YIELD: Part = Part::new("keep_yield", "XIAOHU_NATIVE_PC_KEEP_YIELD", When::WithFew);
/// Who waits for his turn in a queue lets the others run ([`super::queue_turn`]). Not by itself: measured 28 Dec 2026 together with [`LOCK_LOOP`] on 16
/// threads, the two cost 10 of 71 frames a second in the city, and brought frames over 40 ms.
pub(crate) static QUEUE_TURN: Part = Part::new("queue_turn", "XIAOHU_NATIVE_PC_QUEUE_TURN", When::Never);

/// A barrier of the engine's for a texture that no change of layout of ours waits for is waited for as well, by everything, where [`EXACT_WAITS`] is off
/// (`render/recorder.rs`, `at_the_same_place`): what is copied into while an earlier program may still read it, and targets and depth that stay ones.
/// Without it such a program can read half of the old and half of the new. Not by itself until a run has shown what it costs.
pub(crate) static TEXTURE_WAITS: Part = Part::new("texture_waits", "XIAOHU_NATIVE_PC_TEXTURE_WAITS", When::Never);
/// Between two commands of the engine's it is waited for what the engine says, not for everything (`render/waits.rs`). Not by itself until a run on each
/// kind of card has shown the same pictures: the engine is known to forget waits, and one for everything hides whatever else it forgets.
pub(crate) static EXACT_WAITS: Part = Part::new("exact_waits", "XIAOHU_NATIVE_PC_EXACT_WAITS", When::Never);
/// Compute-touching barriers on the graphics queue wait for what the engine says instead of draining the whole card (`render/waits.rs`, `render/recorder.rs`),
/// a texture that leaves `UNORDERED_ACCESS` for shader/copy reading with a layout barrier of our own skips its redundant global wait, and on NVIDIA remaining
/// waits and textures at home leave out render targets and depth (`render/layouts.rs`). Not by itself until a run has shown the same pictures and what it saves.
pub(crate) static COMPUTE_WAITS: Part = Part::new("compute_waits", "XIAOHU_NATIVE_PC_COMPUTE_WAITS", When::Never);
/// Ray-structure builds use narrow waits (`Waits::Beside`, or `Waits::Own` on RX 6000) and leave out targets and depth on entry on NVIDIA, unpack shared
/// buffers once per batch sorted by pipeline, cache prebuild sizes, and cache dynamic BLAS refit scratch and unpacked 16-bit index buffers (`render/rays.rs`,
/// `render/structures.rs`). Not by itself until a run has shown the same pictures and what it saves.
pub(crate) static RAY_BUILDS_FAST: Part = Part::new("ray_builds_fast", "XIAOHU_NATIVE_PC_RAY_BUILDS_FAST", When::Never);
/// How long a packed list of triangles is, is looked up at the first update of the ray structure built of it and kept for the next ones
/// (`render/structures.rs`, `Lengths`). Not by itself until a run has shown the same pictures and what it saves.
pub(crate) static RAY_LENGTHS_KEPT: Part = Part::new("ray_lengths_kept", "XIAOHU_NATIVE_PC_RAY_LENGTHS_KEPT", When::Never);
/// Between two lists on the graphics queue there is one wait, at the end of the first (`render/recorder.rs`, `begin`).
pub(crate) static ONE_WAIT: Part = Part::new("one_wait", "XIAOHU_NATIVE_PC_ONE_WAIT", When::Always);
/// What changes a texture's layout several times before a command is one barrier for each part (`render/layouts.rs`).
pub(crate) static FEWER_CHANGES: Part = Part::new("fewer_changes", "XIAOHU_NATIVE_PC_FEWER_CHANGES", When::Always);
/// What the engine says is not needed any more of a depth texture is not copied to where shaders write it anew (`render/layouts.rs`, `Tracker::anew`).
/// (Not by itself until a run has shown the same pictures: a copy too few is a hole in the depth.)
pub(crate) static DISCARDS: Part = Part::new("discards", "XIAOHU_NATIVE_PC_DISCARDS", When::Never);
/// Rows go back to the title's memory only for textures whose address it has (`render/asked.rs`). On by itself (`=0` turns it off).
pub(crate) static ROWS_ASKED: Part = Part::new("rows_asked", "XIAOHU_NATIVE_PC_ROWS_ASKED", When::Always);
/// The title's own compute runs beside its draws ([`super::threads_async`]).
pub(crate) static SECOND_QUEUE: Part = Part::new("second_queue", "XIAOHU_NATIVE_SECOND_QUEUE", When::Never);
/// With [`SECOND_QUEUE`]: one more kind of the title's passes goes to the queues of its own, of those that stay beside the draws by themselves
/// ([`super::threads_async`], `MORE`; the number is the kind's bit in the title's own word of what may go there). The title lets each of them go there
/// itself, as on the console, so what they read and write is in order there; whether frames get shorter with any of them nobody has measured here kind by
/// kind. `400` is the light of the water, in which a Radeon hung in another engine. All of them on NVIDIA's cards alone until somebody says otherwise. Off
/// by themselves until a run has shown each.
pub(crate) static QUEUE_MORE_4: Part = Part::new("queue_more_4", "XIAOHU_NATIVE_SECOND_QUEUE_MORE_4", When::Never);
pub(crate) static QUEUE_MORE_8: Part = Part::new("queue_more_8", "XIAOHU_NATIVE_SECOND_QUEUE_MORE_8", When::Never);
pub(crate) static QUEUE_MORE_200: Part = Part::new("queue_more_200", "XIAOHU_NATIVE_SECOND_QUEUE_MORE_200", When::Never);
pub(crate) static QUEUE_MORE_8000: Part = Part::new("queue_more_8000", "XIAOHU_NATIVE_SECOND_QUEUE_MORE_8000", When::Never);
pub(crate) static QUEUE_MORE_400: Part = Part::new("queue_more_400", "XIAOHU_NATIVE_SECOND_QUEUE_MORE_400", When::Never);
/// A second thread makes the driver's calls of long recording jobs (`render/scribe.rs`).
pub(crate) static SCRIBE: Part = Part::new("scribe", "XIAOHU_NATIVE_PC_SCRIBE", When::Never);
/// Big buffers go to the card beside the engine's threads (`render/porter.rs`).
pub(crate) static PORTER: Part = Part::new("porter", "XIAOHU_NATIVE_PC_PORTER", When::Never);
/// Of a buffer that the engine fills again and again only the bytes that changed go to the card (`render/changed.rs`).
pub(crate) static CHANGED_BYTES: Part = Part::new("changed_bytes", "XIAOHU_NATIVE_PC_CHANGED_BYTES", When::Never);
/// Of the bones' and the vehicles' buffers, of which the engine fills a few entries each frame, only these go to the card (`render/noted.rs`). Not by itself
/// until a run has shown what it is worth.
pub(crate) static NOTED_SLOTS: Part = Part::new("noted_slots", "XIAOHU_NATIVE_PC_NOTED_SLOTS", When::Never);
/// Of the lasting data only the pages somebody wrote to since the frame before go to the card, as Windows names them (`render/cached.rs`). Each of them costs
/// the thread that writes it first a fault. Not by itself until a run has shown what it is worth.
pub(crate) static LASTING_WATCH: Part = Part::new("lasting_watch", "XIAOHU_NATIVE_CACHED_LASTING_WATCH", When::Never);
/// Eight places of the engine's write their buffers straight to the card, without a copy in its own memory (`render/through.rs`).
pub(crate) static WRITES_THROUGH: Part = Part::new("writes_through", "XIAOHU_NATIVE_PC_WRITES_THROUGH", When::Always);
/// For measuring alone: held off, the library makes no pictures between and what was in them before is shown (`render/screen_generated.rs`); and pictures are
/// made and none is shown. So one run says what each costs a frame, with all it does to the engine's own work.
pub(crate) static FG_PASS: Part = Part::new("fg_pass", "XIAOHU_NATIVE_FG_PASS", When::Always);
pub(crate) static FG_SHOW: Part = Part::new("fg_show", "XIAOHU_NATIVE_FG_SHOW", When::Always);
/// The thread that shows generated pictures sleeps nearly to the end of a wait and is woken by the card, where it else yields before each picture, at a
/// priority above the engine's threads, and asks the card again and again.
pub(crate) static FG_SLEEPS: Part = Part::new("fg_sleeps", "XIAOHU_NATIVE_FG_SLEEPS", When::Never);
/// Before new pictures are made the engine's queue waits for the window's only as far as that reads the ones that are written now.
pub(crate) static FG_OWN_WAITS: Part = Part::new("fg_own_waits", "XIAOHU_NATIVE_FG_OWN_WAITS", When::Never);
/// People a few steps away have fewer joints and a simpler look ([`super::body_detail`]). It is seen, so never by itself.
pub(crate) static BODY_DETAIL: Part = Part::new("body_detail", "XIAOHU_NATIVE_BODY_DETAIL", When::Never);
/// The same by the screen's lines, only the distances; and each third of it alone, to measure. Not by themselves until a run has shown what they are worth.
pub(crate) static BODY_BY_SCREEN: Part = Part::new("body_by_screen", "XIAOHU_NATIVE_BODY_BY_SCREEN", When::Never);
pub(crate) static BODY_JOINTS: Part = Part::new("body_joints", "XIAOHU_NATIVE_BODY_JOINTS", When::Never);
pub(crate) static BODY_LOOKS: Part = Part::new("body_looks", "XIAOHU_NATIVE_BODY_LOOKS", When::Never);
pub(crate) static BODY_COUNTS: Part = Part::new("body_counts", "XIAOHU_NATIVE_BODY_COUNTS", When::Never);
/// Who is far away moves as often a second as the title's own numbers say, not more often with shorter frames ([`super::far_beat`]). It changes what the game
/// works out. Not by itself until a run has shown what it is worth, and somebody has looked.
pub(crate) static FAR_BEAT: Part = Part::new("far_beat", "XIAOHU_NATIVE_PC_FAR_BEAT", When::Never);
/// While no water is in the picture the title works it out 30 times a second, not in every frame ([`super::water_rest`]). Not by itself until a run has shown
/// what it is worth, and that nothing floats otherwise.
pub(crate) static WATER_REST: Part = Part::new("water_rest", "XIAOHU_NATIVE_PC_WATER_REST", When::Never);
/// The sun's shadows near the eye have sharper edges ([`super::shadow_sharpness`]). It is seen, so never by itself.
pub(crate) static SHADOW_SHARPNESS: Part = Part::new("shadow_sharpness", "XIAOHU_NATIVE_SHADOW_SHARPNESS", When::Never);
/// Sun maps wider than High's 2048 points keep High's depth bias, against rings of shadow in low sun ([`super::sun_bias`]). It is seen, so never by itself.
/// (Not among those that take turns: the title works the bias out when settings are applied, not in every frame.)
pub(crate) static SUN_BIAS_HIGH: Part = Part::new("sun_bias_high", "XIAOHU_NATIVE_SUN_BIAS_HIGH", When::Never);
/// Strands of hair are one drawn pixel wide with DLSS, and not blurred close by (`render/hair.rs`; NVIDIA alone). Not by itself until somebody has compared
/// the pictures.
pub(crate) static FINE_HAIR: Part = Part::new("fine_hair", "XIAOHU_NATIVE_FINE_HAIR", When::Never);
/// With ray tracing, what floors, paint and windows mirror goes into a longer history of ours, so that it does not crawl and sparkle (`render/smooth/mirrored.rs`).
/// Not by itself until somebody has compared the pictures.
pub(crate) static CALM_REFLECTIONS: Part = Part::new("calm_reflections", "XIAOHU_NATIVE_CALM_REFLECTIONS", When::Never);
/// Without ray tracing, what faces the eye gets some of the light from behind it, which the picture does not show: a face with a lamp behind it is not as dark
/// (`render/estimate.rs`, `makes_up_behind`). Rooms are lit as with [`ROOM_CONTRAST`] then. Not by itself until somebody has compared the pictures.
pub(crate) static LIGHT_BEHIND: Part = Part::new("light_behind", "XIAOHU_NATIVE_LIGHT_BEHIND", When::Never);
/// With ray tracing the two caches of bounced light are made anew 30 times a second, not in every frame ([`super::probe_rest`]). Not by itself until a run has
/// shown what it is worth and that lamps, doors and headlights look the same.
pub(crate) static PROBE_REST: Part = Part::new("probe_rest", "XIAOHU_NATIVE_PC_PROBE_REST", When::Never);
/// With ray tracing the rays of the light around are traced 30 times a second, not in every frame, while the view does not turn ([`super::gather_rest`]). Not by
/// itself until a run has shown what it is worth, and films that nothing trails.
pub(crate) static GATHER_REST: Part = Part::new("gather_rest", "XIAOHU_NATIVE_PC_GATHER_REST", When::Never);
/// The same for the reflections on solid things ([`super::mirror_rest`]).
pub(crate) static MIRROR_REST: Part = Part::new("mirror_rest", "XIAOHU_NATIVE_PC_MIRROR_REST", When::Never);
/// **Is seen.** With [`GATHER_REST`] or [`MIRROR_REST`]: they go on resting while the camera moves slowly and evenly, a walk or a slow look around, where
/// by themselves they rest only while the view all but stands ([`super::gather_rest`], `walk`). The light around and the reflections are then one frame old
/// in every other frame while one moves. Fewer rays, so never by itself: a player's choice once somebody has seen pictures.
pub(crate) static REST_WALK: Part = Part::new("rest_walk", "XIAOHU_NATIVE_PC_REST_WALK", When::Never);
/// The waves of the shallow water are worked out once for each of their own steps, not in every frame ([`super::wave_rest`]). Not by itself until a run at the
/// shore has shown what it is worth, and that nothing in the water jumps.
pub(crate) static WAVE_REST: Part = Part::new("wave_rest", "XIAOHU_NATIVE_PC_WAVE_REST", When::Never);
/// With ray tracing the fog is made 30 times a second and carried over in the frames between ([`super::fog_rest`]). Not by itself until a run has shown what
/// it is worth, and films that smoke and light cones move evenly.
pub(crate) static FOG_REST: Part = Part::new("fog_rest", "XIAOHU_NATIVE_PC_FOG_REST", When::Never);
/// The same without ray tracing, where the console makes its fog 60 times a second ([`super::fog_rest`]): for those who play without rays, as nearly everybody
/// with a Radeon does. Not by itself: no card has run it so, and its three programs of ours have run on no Radeon.
pub(crate) static FOG_REST_RAYLESS: Part = Part::new("fog_rest_rayless", "XIAOHU_NATIVE_PC_FOG_REST_RAYLESS", When::Never);
/// What the title draws on the processor to know what is hidden is drawn with wider registers ([`super::hidden_wide`]). Not by itself until a run has shown what
/// it is worth.
pub(crate) static HIDDEN_WIDE: Part = Part::new("hidden_wide", "XIAOHU_NATIVE_PC_HIDDEN_WIDE", When::Never);
/// While no effect has solid pieces of its own in the picture, the card does not look for any ([`super::empty_effects`]). Not by itself until a run has shown what it is worth,
/// and that effects look the same.
pub(crate) static EMPTY_EFFECTS: Part = Part::new("empty_effects", "XIAOHU_NATIVE_PC_EMPTY_EFFECTS", When::Never);
static NOTHING: Part = Part::new("nothing", "XIAOHU_NATIVE_PC_NOTHING", When::Never);

/// Who waits for a lock looks before it reaches ([`super::lock_loop`]). (Bytes that a thread may stand in cannot change while the game runs.) Not by itself,
/// for what [`QUEUE_TURN`] says.
pub(crate) static LOCK_LOOP: Part = Part::new("lock_loop", "XIAOHU_NATIVE_PC_LOCK_LOOP", When::Never);

/// Draws of a frame that are shown the same buffer share one slot of the views' ring (`render/recorder.rs`, `slot_of_cell`). Not by itself until a run has
/// shown the same pictures.
pub(crate) static SAME_VIEWS: Part = Part::new("same_views", "XIAOHU_NATIVE_PC_SAME_VIEWS", When::Never);

/// A draw or a dispatch takes its list without counting that it has it, and looks whether the engine said something before it takes that
/// (`render/recorder.rs`, `lent` and `Inbox::take`): fewer locked instructions, each of which may wait for what was written for the card. Not by itself until
/// a run has shown what it is worth.
pub(crate) static FEWER_LOCKS: Part = Part::new("fewer_locks", "XIAOHU_NATIVE_PC_FEWER_LOCKS", When::Never);

/// Reuses tables across programs with identical table layouts, resolves persistent table words in one load from `Views::told`, hoists table-line kind
/// dispatch, and deduplicates identical built table word rows in the frame (`render/recorder.rs`, `render/views.rs`). Not by itself until a run has shown
/// what it is worth.
pub(crate) static FAST_TABLES: Part = Part::new("fast_tables", "XIAOHU_NATIVE_PC_FAST_TABLES", When::Never);

/// Caches ray-structure lookups per list with a single-lock fallback, skips unchanged vertex/index backing walks and depth-state indirections, avoids
/// duplicate transient constant reads, and skips no-op atomic swaps after write-combined stores (`render/recorder.rs`, `render/structures.rs`, `render/rays.rs`,
/// `render/views.rs`). Not by itself until a run has shown what it is worth.
pub(crate) static FAST_STAGE: Part = Part::new("fast_stage", "XIAOHU_NATIVE_PC_FAST_STAGE", When::Never);

#[cfg(test)]
thread_local! {
    /// Per-thread override for [`FAST_TABLES`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_FAST_TABLES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Per-thread override for [`FAST_STAGE`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_FAST_STAGE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[inline]
pub(crate) fn fast_tables_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_FAST_TABLES.get() {
        return on;
    }
    FAST_TABLES.on()
}

#[inline]
pub(crate) fn fast_stage_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_FAST_STAGE.get() {
        return on;
    }
    FAST_STAGE.on()
}

/// A mesh draw whose numbers the card reads takes the number of its groups for the number of its commands as well (`render/recorder.rs`, `counts_itself`). By
/// itself; the picture is the same.
pub(crate) static EMPTY_MESH: Part = Part::new("empty_mesh", "XIAOHU_NATIVE_PC_EMPTY_MESH", When::Always);

/// A dispatch whose numbers the card reads does the same with its groups in x (`render/recorder.rs`, `counts_itself`). With rays the title runs a program over
/// each kind of surface they may have hit, and two in three of a frame's some 1,300 such dispatches have nothing to do. Not by itself until a run has shown
/// what it is worth.
pub(crate) static EMPTY_DISPATCH: Part = Part::new("empty_dispatch", "XIAOHU_NATIVE_PC_EMPTY_DISPATCH", When::Never);

/// In a fight cars keep their full detail less far ([`super::car_detail`]). Not by itself: one can see it.
pub(crate) static FIGHT_CARS: Part = Part::new("fight_cars", "XIAOHU_NATIVE_FIGHT_CARS", When::Never);

/// Cars drop to simpler models by the lines that are drawn, relative to Series X's 1440 drawn lines ([`super::car_detail`]). Off until measured.
pub(crate) static CARS_BY_DRAWN: Part = Part::new("cars_by_drawn", "XIAOHU_NATIVE_CARS_BY_DRAWN", When::Never);

/// Groups of plants on bones that cannot come into the picture, however the wind blows, are not drawn (`render/nvidia.rs`, `votes`; NVIDIA alone). Not by
/// itself until a run among many plants has shown what it saves.
pub(crate) static GROUP_VOTE: Part = Part::new("group_vote", "XIAOHU_NATIVE_GROUP_VOTE", When::Never);

/// The ground's plants thin out and end at a distance (`render/nvidia.rs`, `plants_near`; NVIDIA alone). It is seen, so never by itself.
pub(crate) static GRASS_NEAR: Part = Part::new("grass_near", "XIAOHU_NATIVE_GRASS_NEAR", When::Never);

/// Far trees and bushes go without a share of their leaves, and the others grow (`render/nvidia.rs`, `far_leaves`; NVIDIA alone). It is seen, so never by
/// itself.
pub(crate) static FAR_LEAVES: Part = Part::new("far_leaves", "XIAOHU_NATIVE_FAR_LEAVES", When::Never);

/// Leaves, fences and nets throw no sun shadow far away (`render/purpose.rs`, `is_far_cutout`; every card). It is seen, so never by itself.
pub(crate) static CUTOUT_SHADOWS_NEAR: Part = Part::new("cutout_shadows_near", "XIAOHU_NATIVE_CUTOUT_SHADOWS_NEAR", When::Never);

/// The far pictures of trees throw no sun shadow into the two far maps of the sun's four, or into none (`render/shadow_rests.rs`; every card). Both are
/// seen, so never by themselves.
pub(crate) static IMPOSTER_SHADOWS_NEAR: Part = Part::new("imposter_shadows_near", "XIAOHU_NATIVE_IMPOSTER_SHADOWS_NEAR", When::Never);
pub(crate) static NO_IMPOSTER_SHADOWS: Part = Part::new("no_imposter_shadows", "XIAOHU_NATIVE_NO_IMPOSTER_SHADOWS", When::Never);

/// The sun's shadows go to maps of half the width only when the title has asked for them for five seconds ([`super::sun_form`]). Not by itself until a run
/// has shown that they jump without it.
pub(crate) static STEADY_SUN_SHADOWS: Part = Part::new("steady_sun_shadows", "XIAOHU_NATIVE_PC_STEADY_SUN_SHADOWS", When::Never);

/// Groups of triangles that this frame's own first depth hides are left out by a closer test behind the title's (`render/nvidia.rs`, `closer`; NVIDIA alone):
/// those of single objects, cars among them, and those of trees, plants and the distant city. Neither by itself until a run has shown what it saves; the second
/// can also miss a leaf the wind takes out of its group's sphere.
pub(crate) static CLOSER_THINGS: Part = Part::new("closer_things", "XIAOHU_NATIVE_SKIP_HIDDEN", When::Never);
pub(crate) static CLOSER_PLANTS: Part = Part::new("closer_plants", "XIAOHU_NATIVE_SKIP_HIDDEN_PLANTS", When::Never);

/// The bounds of the particles' emitters lie in the card's memory and come back (`render/rings.rs`). (Chosen when a buffer is made.)
pub(crate) static RINGS: Part = Part::new("rings", "XIAOHU_NATIVE_PC_RINGS", When::Never);

/// Targets and depth textures are made for the value the engine says it clears them to (`render/textures.rs`). (Most are made once.)
pub(crate) static CLEAR_VALUES: Part = Part::new("clear_values", "XIAOHU_NATIVE_PC_CLEAR_VALUES", When::Always);

/// Anisotropic texture filtering of the engine's dynamic samplers is capped (`render/samplers.rs`; default 4 samples, `XIAOHU_NATIVE_ANISO_CAP_MAX=<0 to 16>`).
/// Off until measured; takes turns in one run without a new pack or pipelines.
pub(crate) static ANISO_CAP: Part = Part::new("aniso_cap", "XIAOHU_NATIVE_ANISO_CAP", When::Never);

/// Material textures with an upscaler are read less fine (`render/samplers.rs`; default +0.5 of a level, `XIAOHU_NATIVE_CALM_MIP_BY=<0 to 1>`), also with ray
/// tracing on. Off until measured; takes turns in one run without a new pack or pipelines.
pub(crate) static CALM_MIP: Part = Part::new("calm_mip", "XIAOHU_NATIVE_CALM_MIP", When::Never);
/// Short addresses nobody asks for any more go to others when less than a quarter is left (`render/space.rs`). Without it they are all given out after an hour
/// or so of driving, and from then on views fill the ring: slow, and things are missing. (Above a quarter it does nothing.)
pub(crate) static SECONDS_BACK: Part = Part::new("seconds_back", "XIAOHU_NATIVE_PC_SECONDS_BACK", When::Always);

/// What the processor does not know of the console's is done without an exception ([`super::console_only`]).
pub(crate) static CONSOLE_ONLY: Part = Part::new("console_only", "XIAOHU_NATIVE_PC_CONSOLE_ONLY", When::Always);

/// In phase 15 (`scene, post effects`), leaves out `CS_DepthUpscale` (`render/light.rs`) and runs bloom and the luminance pyramid on alternating
/// two-frame windows (`render/purpose.rs`, `render/recorder.rs`). Off by itself until a run has shown what it saves and how it looks.
pub(crate) static POST_REST: Part = Part::new("post_rest", "XIAOHU_NATIVE_PC_POST_REST", When::Never);

/// In phases 36 (`sky and environment prepass`) and 18 (`reflection map`), runs the sky, cloud and atmosphere compute prepass on alternating
/// two-frame windows (`render/purpose.rs`, `render/recorder.rs`). Off by itself until a run has shown what it saves and how clouds look.
pub(crate) static SKY_REST: Part = Part::new("sky_rest", "XIAOHU_NATIVE_PC_SKY_REST", When::Never);

/// Direct O(1) bitmask lookup for `Plan::entries_of` and `StagePlan::halves_of` instead of binary search (`render/plan.rs`). Off by itself until
/// measured.
pub(crate) static SLOT_INDEX: Part = Part::new("slot_index", "XIAOHU_NATIVE_PC_SLOT_INDEX", When::Never);

/// Shards `Textures::by_object` across 32 cache-line-padded read-write locks to cut reader-count cache-line bouncing across recording threads
/// (`render/textures.rs`). Off by itself until measured.
pub(crate) static TEX_SHARDS: Part = Part::new("tex_shards", "XIAOHU_NATIVE_PC_TEX_SHARD", When::Never);

/// Preloads creation-order sibling graphics pipelines from disk cache when play draws with a never-before-seen pipeline (`render/kin.rs`). Off by
/// itself until measured.
pub(crate) static SHADER_KIN: Part = Part::new("shader_kin", "XIAOHU_NATIVE_SHADER_KIN", When::Never);

/// What draws came to want at a place of the map is asked for from disk before the camera is there the next time, so that no draw stands for it
/// (`render/by_place.rs`, [`super::camera_place`]). Held off, it asks for nothing and learns on; what it brought stays, so a drive with it and one
/// without tell more than its turns. Off by itself until such drives have shown it.
pub(crate) static PIPELINES_BY_PLACE: Part = Part::new("pipelines_by_place", "XIAOHU_NATIVE_PC_PIPELINES_BY_PLACE", When::Never);

/// Uses AVX-512F (with AVX2 fallback) for shadow-buffer comparison in `render/changed.rs`. Off by itself until measured.
pub(crate) static CHANGED_AVX512: Part = Part::new("changed_avx512", "XIAOHU_NATIVE_PC_AVX512", When::Never);

/// Moves periodic renderer reports (`State::say` and `State::limits`) off `frame_ends` onto the `pc-report` thread (`render/hooks.rs`). Off by itself until
/// measured.
pub(crate) static REPORT_APART: Part = Part::new("report_apart", "XIAOHU_NATIVE_PC_REPORT_APART", When::Never);

/// Allocates contiguous tiles within one heap for multi-granule buffers and coalesces contiguous `Space::write` copies (`render/space.rs`). Off by itself
/// until measured.
pub(crate) static CONTIGUOUS_TILES: Part = Part::new("contiguous_tiles", "XIAOHU_NATIVE_PC_CONTIGUOUS_TILES", When::Never);

/// Writes transient ring views to the shader-visible descriptor heap alone, backfilling the plain heap lazily only if a run copies from the slot
/// (`render/views.rs`, `render/recorder.rs`). Off by itself until measured.
pub(crate) static RING_SEEN_ONLY: Part = Part::new("ring_seen_only", "XIAOHU_NATIVE_PC_RING_SEEN_ONLY", When::Never);

/// Coalesces back-to-back `ExecuteCommandLists` submissions on each queue until a wait, write, signal, present, idle drain, or batch cap
/// (`render/submit.rs`, `render/objects.rs`). Off by itself until measured.
pub(crate) static SUBMIT_BATCH: Part = Part::new("submit_batch", "XIAOHU_NATIVE_PC_SUBMIT_BATCH", When::Never);

/// Keeps what the archives give most often unpacked in memory (`system/hot_rpf.rs`), and lets what is asked for seldom go first. Held off, nothing is given
/// out of it, but it is filled all the same. Off by itself until measured.
pub(crate) static RPF_OFTEN: Part = Part::new("rpf_often", "XIAOHU_NATIVE_PC_RPF_OFTEN", When::Never);

/// A texture the title writes again and again takes over the card's object of one like it that is over with, instead of a new one each time
/// (`render/files_card.rs`, `Spare`). Off by itself until measured.
pub(crate) static TEXTURES_AGAIN: Part = Part::new("textures_again", "XIAOHU_NATIVE_PC_TEXTURES_AGAIN", When::Never);

/// The shift and the stride of a view go to the card's two lists only where the slot had others before (`render/views.rs`, `list`). Each such word is a
/// write into the card's memory, past the processor's cache, that the next locked instruction waits for; and most slots are given what they had. Off by
/// itself until measured, by the processor's time and not the frame's.
pub(crate) static LISTS_ONCE: Part = Part::new("lists_once", "XIAOHU_NATIVE_PC_LISTS_ONCE", When::Never);

/// Buffer views that draws describe themselves keep a slot from frame to frame, found again by what they show (`render/kept_views.rs`), in place of a
/// slot of the ring that is written for each draw. Not by itself until a run has shown the same pictures and what it is worth.
pub(crate) static KEPT_VIEWS: Part = Part::new("kept_views", "XIAOHU_NATIVE_PC_KEPT_VIEWS", When::Never);

/// While the PC is short of memory, what is streamed for the card and has a copy there leaves the game's working set: each chunk once, and none that came in
/// the last minute and a half (`system/doubles.rs`). Off by itself until measured.
pub(crate) static COLD_DOUBLES: Part = Part::new("cold_doubles", "XIAOHU_NATIVE_PC_COLD_DOUBLES", When::Never);

/// Of a frame's last recording jobs, those that would end it behind the lighting go ahead of their turn too, as soon as they need not stand in their middle
/// ([`super::order`]). Off by itself until measured: one that goes ahead takes spare blocks of the engine's memory, which the lighting may want.
pub(crate) static TAIL_FIRST: Part = Part::new("tail_first", "XIAOHU_NATIVE_PC_TAIL_FIRST", When::Never);

/// Half of the blocks for commands that the places behind a frame's first job have are spare ones, for whichever recording job asks first
/// ([`super::wide_spare`]): here the long jobs go ahead of their turn, and those live on spare ones. Off by itself until measured: a job near the front can
/// find them gone.
pub(crate) static WIDE_SPARE: Part = Part::new("wide_spare", "XIAOHU_NATIVE_PC_WIDE_SPARE", When::Never);

/// The process stands above the programs of normal priority (`system/priority.rs`, after pull request 30). Its switch takes words of its own (`auto`, `above`,
/// `high`), so that file reads it, and nobody asks [`Part::wanted`] here; held off, the class is normal. Off by itself until a run beside busy programs has
/// shown what it is worth in this engine.
pub(crate) static PROCESS_PRIORITY: Part = Part::new("process_priority", "XIAOHU_NATIVE_PROCESS_PRIORITY", When::Never);

#[cfg(test)]
thread_local! {
    /// Per-thread override for [`KEPT_VIEWS`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_KEPT_VIEWS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Per-thread override for [`LISTS_ONCE`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_LISTS_ONCE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Per-thread override for [`CONTIGUOUS_TILES`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_CONTIGUOUS_TILES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Per-thread override for [`RING_SEEN_ONLY`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_RING_SEEN_ONLY: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Per-thread override for [`SUBMIT_BATCH`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_SUBMIT_BATCH: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Per-thread override for [`TEXTURES_AGAIN`] in unit tests (`None`: follow the switch).
    pub(crate) static TEST_TEXTURES_AGAIN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[inline]
pub(crate) fn textures_again_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TEXTURES_AGAIN.get() {
        return on;
    }
    TEXTURES_AGAIN.on()
}

#[inline]
pub(crate) fn report_apart_on() -> bool {
    REPORT_APART.on()
}

#[inline]
pub(crate) fn contiguous_tiles_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_CONTIGUOUS_TILES.get() {
        return on;
    }
    CONTIGUOUS_TILES.on()
}

#[inline]
pub(crate) fn ring_seen_only_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_RING_SEEN_ONLY.get() {
        return on;
    }
    RING_SEEN_ONLY.on()
}

#[inline]
pub(crate) fn submit_batch_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SUBMIT_BATCH.get() {
        return on;
    }
    SUBMIT_BATCH.on()
}

/// Whether [`LISTS_ONCE`] is put in place: asked once, when the views are made (it costs 8 MiB of memory).
pub(crate) fn lists_once_wanted() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LISTS_ONCE.get() {
        return on;
    }
    LISTS_ONCE.wanted()
}

#[inline]
pub(crate) fn lists_once_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LISTS_ONCE.get() {
        return on;
    }
    LISTS_ONCE.on()
}

/// Whether [`KEPT_VIEWS`] is put in place: asked once, when the views are made (its places are taken from the ring's blocks).
pub(crate) fn kept_views_wanted() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_KEPT_VIEWS.get() {
        return on;
    }
    KEPT_VIEWS.wanted()
}

#[inline]
pub(crate) fn kept_views_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_KEPT_VIEWS.get() {
        return on;
    }
    KEPT_VIEWS.on()
}

/// Those that can take turns.
static PARTS: [&Part; 109] = [
    &RAY_REST, &HITS_REST, &ESTIMATE_SHARED, &REFLECT_ROOM, &REFLECT_SKY, &GLASS_SEES, &ROOM_CONTRAST, &SKY_LIGHT, &SKY_GUARD, &ROOM_SHINE, &AIR_LAMPS, &RAY_AHEAD,
    &RAY_GATHER, &WAKES, &FEW_LOOK, &FEW_AWAKE, &LOOK_FREE, &LOOK_RESTS, &FAST_CORES, &OWN_CORE, &WORLD_JOBS, &KEEP_YIELD, &QUEUE_TURN, &SCRIBE, &PORTER, &CHANGED_BYTES,
    &EXACT_WAITS, &COMPUTE_WAITS, &RAY_BUILDS_FAST, &ONE_WAIT, &FEWER_CHANGES, &DISCARDS, &ROWS_ASKED, &WRITES_THROUGH, &SECOND_QUEUE, &FG_PASS, &FG_SHOW,
    &FG_SLEEPS, &FG_OWN_WAITS, &SAME_VIEWS, &BODY_DETAIL, &BODY_BY_SCREEN, &BODY_JOINTS, &BODY_LOOKS, &BODY_COUNTS, &FIGHT_CARS, &WATER_REST, &CLOSER_THINGS,
    &CLOSER_PLANTS, &GRASS_NEAR, &GROUP_VOTE, &FAR_LEAVES, &PROBE_REST, &GATHER_REST, &MIRROR_REST, &WAVE_REST, &FOG_REST, &CUTOUT_SHADOWS_NEAR,
    &IMPOSTER_SHADOWS_NEAR, &NO_IMPOSTER_SHADOWS,
    &STEADY_SUN_SHADOWS, &SHADOW_SHARPNESS, &FINE_HAIR, &CALM_REFLECTIONS, &LIGHT_BEHIND, &TEXTURE_WAITS, &NOTHING, &FEWER_LOCKS, &FAST_TABLES, &FAST_STAGE,
    &EMPTY_MESH, &CARS_BY_DRAWN, &HIDDEN_WIDE, &EMPTY_EFFECTS, &ANISO_CAP, &CALM_MIP, &POST_REST, &SKY_REST, &SLOT_INDEX, &TEX_SHARDS, &SHADER_KIN,
    &CHANGED_AVX512, &REPORT_APART, &CONTIGUOUS_TILES, &RING_SEEN_ONLY, &SUBMIT_BATCH, &RPF_OFTEN, &TEXTURES_AGAIN, &NOTED_SLOTS, &LASTING_WATCH, &LISTS_ONCE, &KEPT_VIEWS, &RAY_LENGTHS_KEPT, &EMPTY_DISPATCH, &COLD_DOUBLES, &TAIL_FIRST, &FULL_PC, &FAR_BEAT, &FAR_RATES,
    &WIDE_SPARE,
    &PIPELINES_BY_PLACE,
    &PROCESS_PRIORITY,
    &FOG_REST_RAYLESS,
    &QUEUE_MORE_4, &QUEUE_MORE_8, &QUEUE_MORE_200, &QUEUE_MORE_8000, &QUEUE_MORE_400,
    &REST_WALK,
];

// ---------------------------------------------------------------------------
// The turns.
// ---------------------------------------------------------------------------

/// So many parts can take turns in one run, and so many pairs of a row and its opposite there are.
const MOST: usize = 11;
const PAIRS: usize = 12;
const ROW: [bool; MOST] = {
    let (y, n) = (true, false);
    [y, y, n, y, y, y, n, n, n, y, n]
};
/// The frames at the beginning of a turn that do not count: several are under way at once, each still in the form it began with.
const SETTLES: u32 = 12;
/// Longer is no frame but a menu, a film or a loading screen.
const NO_FRAME: Duration = Duration::from_millis(250);

/// Whether part `part` is on in the first half of pair `pair`: the table's row, moved on by one each time, and a last one with none.
const fn on(pair: usize, part: usize) -> bool {
    pair < PAIRS - 1 && ROW[(part + pair * 5) % MOST]
}

/// What was asked for: the words, and how many frames a turn has.
#[derive(Debug, PartialEq)]
struct Asked<'a> {
    words: Vec<&'a str>,
    frames: u32,
}

fn asked(text: &str) -> Option<Asked<'_>> {
    let (words, frames) = text.split_once(':').map_or((text, Ok(60)), |(words, frames)| (words, frames.trim().parse()));
    let words: Vec<_> = words.split(',').map(str::trim).filter(|word| !word.is_empty()).collect();
    let frames = frames.ok().filter(|n| (2 * SETTLES..=6000).contains(n))?;
    let twice = words.iter().enumerate().any(|(n, word)| words[..n].contains(word));
    (!words.is_empty() && words.len() <= MOST && !twice).then_some(Asked { words, frames })
}

/// Those that take turns, and how long each of these is.
fn those() -> &'static (Vec<&'static Part>, u32) {
    static THOSE: OnceLock<(Vec<&'static Part>, u32)> = OnceLock::new();
    THOSE.get_or_init(|| {
        let Ok(text) = std::env::var("XIAOHU_NATIVE_PC_PARTS") else { return (Vec::new(), 0) };
        let find = |word: &&str| PARTS.into_iter().find(|part| part.word == *word);
        match asked(&text).and_then(|a| Some((a.words.iter().map(find).collect::<Option<Vec<_>>>()?, a.frames))) {
            Some(those) => those,
            None => {
                let all: Vec<_> = PARTS.iter().map(|part| part.word).collect();
                tracing::warn!("the engine: XIAOHU_NATIVE_PC_PARTS={text} says nothing: up to {MOST} of {all:?}, with commas between them, and perhaps :<frames>");
                (Vec::new(), 0)
            }
        }
    })
}

/// `XIAOHU_NATIVE_RT_FASTER=1`, the row "More fps with ray tracing" of F1 (off by itself): [`PROBE_REST`], [`GATHER_REST`] and [`MIRROR_REST`] together, from the
/// next start on. What a switch of their own says goes first. With Ray Reconstruction, which wants the rays of every frame, only the first does anything.
const RT_FASTER: &str = "XIAOHU_NATIVE_RT_FASTER";

/// Whether the part with this switch is one of the three and can be there. `steps`: the programs of the light around are the ones written by hand; `calm`: what
/// is mirrored is held in a longer history of ours. Either runs a program of its own where one of the three needs the pack's, so that one stays away.
fn is_rt_faster(switch: &str, steps: bool, calm: bool) -> bool {
    [(PROBE_REST.switch, true), (GATHER_REST.switch, !steps), (MIRROR_REST.switch, !calm)].contains(&(switch, true))
}

/// Whether that one word asks for the part with this switch. (Nothing is kept of it: other parts ask before the menu's file has said the word.)
fn rt_faster(switch: &str) -> bool {
    use xiaohu_native_core::switch::on;
    let by_another = crate::render::faster_rays::asks(RT_FASTER);
    if !is_rt_faster(switch, false, false) || !(on(RT_FASTER) || by_another) {
        return false;
    }
    // (In two pieces: that switch comes into the tree with its programs, and into the list of all switches with them.)
    let steps = on(concat!("XIAOHU_NATIVE_", "STEPS_BY_HAND"));
    let calm = on(CALM_REFLECTIONS.switch) || takes_turns(CALM_REFLECTIONS.word);
    let there = is_rt_faster(switch, steps, calm);
    let word = if by_another { crate::render::faster_rays::SWITCH } else { RT_FASTER };
    tracing::info!("the engine: {switch} is {} ({word}=1)", if there { "asked for" } else { "left out, for another program of ours runs in its place" });
    there
}

/// `XIAOHU_NATIVE_RT_OFF_LOOK=1` (off by itself): [`ROOM_CONTRAST`], [`REFLECT_ROOM`], [`GLASS_SEES`] and [`AIR_LAMPS`] together, for rooms and
/// reflections without ray tracing. [`SKY_LIGHT`] and [`REFLECT_SKY`] stay off, so roofs and bridges do not take the open sky's light. What a switch of
/// their own says goes first; with ray tracing on none of the four runs.
const RT_OFF_LOOK: &str = "XIAOHU_NATIVE_RT_OFF_LOOK";

/// Whether the part with this switch is one of the four for rooms and reflections without rays.
fn is_rt_off_look(switch: &str) -> bool {
    [ROOM_CONTRAST.switch, REFLECT_ROOM.switch, GLASS_SEES.switch, AIR_LAMPS.switch].contains(&switch)
}

/// Whether that one word asks for the part with this switch.
fn rt_off_look(switch: &str) -> bool {
    if !is_rt_off_look(switch) || !xiaohu_native_core::switch::on(RT_OFF_LOOK) {
        return false;
    }
    tracing::info!("the engine: {switch} is asked for ({RT_OFF_LOOK}=1)");
    true
}

/// `XIAOHU_NATIVE_RAYLESS_LIGHT=1`, the row "Better light without ray tracing" of F1: [`GLASS_SEES`], [`REFLECT_SKY`], [`SKY_LIGHT`] and [`SKY_GUARD`] together,
/// from the next start on: windows reflect what the screen shows and the sky beyond it, shade under the open sky keeps the sky's light, and under a roof that
/// light is held down. What a switch of their own says goes first, so each can be held off alone; with ray tracing on none of them is asked.
pub(crate) const RAYLESS_LIGHT: &str = "XIAOHU_NATIVE_RAYLESS_LIGHT";

/// Whether that row is on where nobody chose. Not yet: under a house on stilts the sky's light was too bright and too blue against rays (1 Jan 2027), which is
/// what [`SKY_GUARD`] is for, and nobody has seen a picture with that one.
pub(crate) const RAYLESS_LIGHT_BY_ITSELF: bool = false;

/// Whether the part with this switch is one of the four for light without rays.
fn is_rayless_light(switch: &str) -> bool {
    [GLASS_SEES.switch, REFLECT_SKY.switch, SKY_LIGHT.switch, SKY_GUARD.switch].contains(&switch)
}

/// Whether that one word asks for the part with this switch.
fn rayless_light(switch: &str) -> bool {
    if !is_rayless_light(switch) || !xiaohu_native_core::switch::on(RAYLESS_LIGHT) {
        return false;
    }
    tracing::info!("the engine: {switch} is asked for ({RAYLESS_LIGHT}=1)");
    true
}

fn takes_turns(word: &str) -> bool {
    those().0.iter().any(|part| part.word == word)
}

/// A scene holds a part off, or lets it go on: two pictures of one moment then differ by that part alone. Only for one that this run has in place (its switch
/// says 1), and where none take turns, for these would not leave it so.
pub(crate) fn hold(word: &str, on: bool) -> Result<(), String> {
    let part = PARTS.into_iter().find(|part| part.word == word).ok_or_else(|| format!("no part is called `{word}`"))?;
    if !those().0.is_empty() {
        return Err("parts take turns in this run (XIAOHU_NATIVE_PC_PARTS)".into());
    }
    hold_this(part, on)
}

fn hold_this(part: &Part, on: bool) -> Result<(), String> {
    if !part.is_in_place() {
        return Err(format!("it is not in place in this run ({}=1?)", part.switch));
    }
    part.held.store(!on, Relaxed);
    super::shadow_sharpness::follow();
    Ok(())
}

/// How many frames took so many tenths of a millisecond, with a part and without it.
type Times = [[u32; 2048]; 2];

struct Turns {
    /// The frame, counted from the first one of the world's.
    frame: u32,
    /// Of the turn under way: how many frames count, and how long they took (milliseconds).
    count: u32,
    sum: f64,
    /// Of the pair under way, the first half's mean; none: it had no frame that counts.
    first: Option<f64>,
    /// For each pair of the round under way, by how much its first half was longer than its second.
    pairs: [Option<f64>; PAIRS],
    /// Of all whole rounds: for each part by how many milliseconds the frames were longer with it, added up, and the same squared.
    rounds: u32,
    longer: [[f64; 2]; MOST],
    times: Vec<Times>,
}

/// A frame's place: the pair, whether it is its second half, and which frame of the turn.
fn place(frame: u32, frames: u32) -> (usize, bool, u32) {
    let turn = frame / frames;
    (turn as usize / 2 % PAIRS, turn % 2 == 1, frame % frames)
}

impl Turns {
    fn new(parts: usize) -> Turns {
        Turns { frame: 0, count: 0, sum: 0.0, first: None, pairs: [None; PAIRS], rounds: 0, longer: [[0.0; 2]; MOST], times: vec![[[0; 2048]; 2]; parts] }
    }

    /// Whether part `part` is on in the frame that is under way.
    fn on(&self, part: usize, frames: u32) -> bool {
        let (pair, second, _) = place(self.frame, frames);
        on(pair, part) != second
    }

    /// A frame was shown that took so long, in turns of `frames`.
    fn one(&mut self, took: Duration, frames: u32) {
        let (pair, second, at) = place(self.frame, frames);
        if at >= SETTLES && took < NO_FRAME {
            let ms = took.as_secs_f64() * 1000.0;
            self.count += 1;
            self.sum += ms;
            for part in 0..self.times.len() {
                let on = self.on(part, frames);
                self.times[part][usize::from(on)][((ms * 10.0) as usize).min(2047)] += 1;
            }
        }
        if at + 1 == frames {
            // (A turn that was half a menu says nothing.)
            let mean = (self.count >= (frames - SETTLES) / 2).then(|| self.sum / f64::from(self.count));
            (self.count, self.sum) = (0, 0.0);
            if second {
                self.pairs[pair] = self.first.zip(mean).map(|(first, second)| first - second);
                if pair + 1 == PAIRS {
                    self.round();
                }
            } else {
                self.first = mean;
            }
        }
        self.frame += 1;
    }

    /// All pairs are through: what they say of each part. (Every part is on in the first half of six of the twelve and in the second of the others, and
    /// of each two parts the pairs agree on six: so the others drop out of a part's sum, and so does what a second half is longer for.)
    fn round(&mut self) {
        let pairs = std::mem::replace(&mut self.pairs, [None; PAIRS]);
        if pairs.iter().any(Option::is_none) {
            return;
        }
        self.rounds += 1;
        for part in 0..self.times.len() {
            let longer = pairs.iter().enumerate().map(|(pair, first)| if on(pair, part) { first.unwrap_or(0.0) } else { -first.unwrap_or(0.0) }).sum::<f64>() / PAIRS as f64;
            self.longer[part][0] += longer;
            self.longer[part][1] += longer * longer;
        }
    }

    /// By how much the frames are longer with a part (milliseconds), and how far off that may be, as the rounds differ.
    fn says(&self, part: usize) -> Option<(f64, f64)> {
        let (n, [sum, squares]) = (f64::from(self.rounds), self.longer[part]);
        let mean = sum / n;
        (self.rounds >= 2).then(|| (mean, 2.0 * ((squares / n - mean * mean).max(0.0) / (n - 1.0)).sqrt()))
    }
}

/// So many of a thousand frames took no longer (milliseconds).
fn no_longer(times: &[u32; 2048], of_thousand: u64) -> f64 {
    let all: u64 = times.iter().map(|&n| u64::from(n)).sum();
    let wanted = (all * of_thousand).div_ceil(1000);
    let mut seen = 0;
    let at = times.iter().position(|&n| {
        seen += u64::from(n);
        seen >= wanted
    });
    at.unwrap_or(0) as f64 / 10.0
}

static TURNS: Mutex<Option<Turns>> = Mutex::new(None);

/// A frame of the world's was shown, so long after the one before it. (One thread shows them.)
pub(crate) fn frame(took: Duration) {
    super::hidden_wide::frame();
    let (parts, frames) = those();
    if parts.is_empty() {
        return;
    }
    let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
    let turns = turns.get_or_insert_with(|| {
        let words: Vec<_> = parts.iter().map(|part| if part.there.load(Relaxed) || part.word == NOTHING.word { part.word.to_string() } else { format!("{} (NOT in place)", part.word) }).collect();
        tracing::info!("parts: these take turns of {frames} frames from here on: {}", words.join(", "));
        Turns::new(parts.len())
    });
    turns.one(took, *frames);
    for (n, part) in parts.iter().enumerate() {
        part.held.store(!turns.on(n, *frames), Relaxed);
    }
    super::shadow_sharpness::follow();
}

/// What each is worth so far, for the log.
pub(crate) fn lines() -> Vec<String> {
    let (parts, _) = those();
    let turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(turns) = turns.as_ref() else { return Vec::new() };
    let line = |(n, part): (usize, &&'static Part)| {
        let (longer, error) = turns.says(n)?;
        let [without, with] = &turns.times[n];
        Some(format!(
            "parts: {}: frames {:.2} ms {} with it, give or take {error:.2} ({} rounds); half within {:.1} with it and {:.1} without, 99 of 100 within {:.1} and {:.1}, 999 of 1000 \
             within {:.1} and {:.1}",
            part.word,
            longer.abs(),
            if longer < 0.0 { "shorter" } else { "longer" },
            turns.rounds,
            no_longer(with, 500),
            no_longer(without, 500),
            no_longer(with, 990),
            no_longer(without, 990),
            no_longer(with, 999),
            no_longer(without, 999),
        ))
    };
    parts.iter().enumerate().filter_map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_asked_for() {
        let of = |words: &[&'static str], frames| Some(Asked { words: words.to_vec(), frames });
        assert_eq!(asked("a"), of(&["a"], 60));
        assert_eq!(asked(" a, b:120"), of(&["a", "b"], 120));
        for not in ["", ":60", "a:", "a:5", "a,a", "a:x", "a,b,c,d,e,f,g,h,i,j,k,l"] {
            assert_eq!(asked(not), None, "{not}");
        }
    }

    #[test]
    fn every_part_has_a_word_and_a_switch_of_its_own() {
        for (n, part) in PARTS.iter().enumerate() {
            assert!(part.switch.starts_with("XIAOHU_NATIVE_") && !part.word.contains([',', ':', ' ']), "{}", part.word);
            assert!(PARTS[..n].iter().all(|other| other.word != part.word && other.switch != part.switch), "{}", part.word);
            assert!(part.works(), "nobody held it off");
        }
    }

    #[test]
    fn one_word_asks_for_the_three_that_let_rays_rest() {
        let three = [&PROBE_REST, &GATHER_REST, &MIRROR_REST];
        let of = |steps: bool, calm: bool| three.map(|part| is_rt_faster(part.switch, steps, calm));
        assert_eq!(of(false, false), [true; 3]);
        // Where another program runs in the place of the pack's, the part that needs that one stays away.
        assert_eq!([of(true, false), of(false, true), of(true, true)], [[true, false, true], [true, true, false], [true, false, false]]);
        // It asks for nothing else.
        for part in PARTS.iter().filter(|part| three.iter().all(|one| one.switch != part.switch)) {
            assert!(!is_rt_faster(part.switch, false, false) && !rt_faster(part.switch), "{}", part.word);
        }
        // Without a word nobody has it.
        let words = [RT_FASTER, "XIAOHU_NATIVE_PC_PARTS", PROBE_REST.switch, GATHER_REST.switch, MIRROR_REST.switch];
        if words.iter().all(|name| std::env::var_os(name).is_none()) {
            assert!(three.iter().all(|part| !part.wanted()));
        }
    }

    /// Both of these switches are named in the renderer too, by one word for several.
    #[test]
    fn faster_rays_ask_for_the_switches_that_are_read_here() {
        let asks = |switch: &str| crate::render::faster_rays::PARTS.contains(&switch);
        assert!(asks(RT_FASTER) && asks(CLOSER_THINGS.switch));
        // (Of the parts themselves it names that one alone: the three that rest come by [`RT_FASTER`], and a switch of theirs goes first.)
        assert_eq!(PARTS.iter().filter(|part| asks(part.switch)).count(), 1);
    }

    #[test]
    fn one_word_asks_for_the_four_for_rooms_without_rays() {
        let four = [&ROOM_CONTRAST, &REFLECT_ROOM, &GLASS_SEES, &AIR_LAMPS];
        assert!(four.iter().all(|part| is_rt_off_look(part.switch)));
        // It asks for nothing else, and never for the open sky's light or its reflections.
        for part in PARTS.iter().filter(|part| four.iter().all(|one| one.switch != part.switch)) {
            assert!(!is_rt_off_look(part.switch) && !rt_off_look(part.switch), "{}", part.word);
        }
        // Without a word nobody has it.
        let words = [RT_OFF_LOOK, RAYLESS_LIGHT, "XIAOHU_NATIVE_PC_PARTS", ROOM_CONTRAST.switch, REFLECT_ROOM.switch, GLASS_SEES.switch, AIR_LAMPS.switch];
        if words.iter().all(|name| std::env::var_os(name).is_none()) {
            assert!(four.iter().all(|part| !part.wanted()));
        }
    }

    #[test]
    fn one_word_asks_for_the_four_for_light_without_rays() {
        let four = [&GLASS_SEES, &REFLECT_SKY, &SKY_LIGHT, &SKY_GUARD];
        assert!(four.iter().all(|part| is_rayless_light(part.switch)));
        // It asks for nothing else: not for what changes rooms, and not for what the other word for rooms alone brings.
        for part in PARTS.iter().filter(|part| four.iter().all(|one| one.switch != part.switch)) {
            assert!(!is_rayless_light(part.switch) && !rayless_light(part.switch), "{}", part.word);
        }
        // Without a word nobody has it, and the row is not on by itself before somebody has seen the guard's pictures.
        let words = [RAYLESS_LIGHT, RT_OFF_LOOK, "XIAOHU_NATIVE_PC_PARTS", GLASS_SEES.switch, REFLECT_SKY.switch, SKY_LIGHT.switch, SKY_GUARD.switch];
        if words.iter().all(|name| std::env::var_os(name).is_none()) {
            assert!(four.iter().all(|part| !part.wanted()));
        }
        assert!(!RAYLESS_LIGHT_BY_ITSELF);
        // The guard can be held off and let go again while the game runs, as the three it goes with.
        assert!(four.iter().all(|part| PARTS.iter().any(|one| one.word == part.word)));
    }

    #[test]
    fn a_scene_holds_only_what_is_there() {
        assert!(hold("no_such_part", false).is_err());
        // (One of its own: other tests look whether those of the list work.)
        let part = Part::new("a_tests", "XIAOHU_NATIVE_TEST_PART", When::Never);
        assert!(hold_this(&part, false).is_err() && part.works(), "not in place");
        part.there.store(true, Relaxed);
        assert!(hold_this(&part, false).is_ok() && !part.works());
        assert!(hold_this(&part, true).is_ok() && part.works());
    }

    #[test]
    fn what_no_run_has_shown_is_not_there_by_itself() {
        for part in [&POST_REST, &SKY_REST, &HITS_REST, &ESTIMATE_SHARED, &REFLECT_ROOM, &REFLECT_SKY, &GLASS_SEES, &ROOM_CONTRAST, &SKY_LIGHT, &SKY_GUARD, &AIR_LAMPS, &LOOK_RESTS, &FAST_CORES, &OWN_CORE, &WAKES, &SAME_VIEWS, &EXACT_WAITS, &COMPUTE_WAITS, &RAY_BUILDS_FAST, &DISCARDS, &RINGS, &CHANGED_BYTES, &FG_SLEEPS, &FG_OWN_WAITS, &FIGHT_CARS, &BODY_DETAIL, &BODY_BY_SCREEN, &BODY_JOINTS, &BODY_LOOKS, &BODY_COUNTS, &WATER_REST, &CLOSER_THINGS, &CLOSER_PLANTS, &GRASS_NEAR, &GROUP_VOTE, &FAR_LEAVES, &PROBE_REST, &GATHER_REST, &MIRROR_REST, &WAVE_REST, &FOG_REST, &CUTOUT_SHADOWS_NEAR, &IMPOSTER_SHADOWS_NEAR, &NO_IMPOSTER_SHADOWS, &STEADY_SUN_SHADOWS, &SHADOW_SHARPNESS, &FINE_HAIR, &CALM_REFLECTIONS, &LIGHT_BEHIND, &TEXTURE_WAITS, &FEWER_LOCKS, &FAST_TABLES, &FAST_STAGE, &CARS_BY_DRAWN, &HIDDEN_WIDE, &EMPTY_EFFECTS, &ANISO_CAP, &CALM_MIP, &SLOT_INDEX, &TEX_SHARDS, &SHADER_KIN, &CHANGED_AVX512, &REPORT_APART, &CONTIGUOUS_TILES, &RING_SEEN_ONLY, &SUBMIT_BATCH, &RPF_OFTEN, &TEXTURES_AGAIN, &NOTED_SLOTS, &LASTING_WATCH, &LISTS_ONCE, &KEPT_VIEWS, &RAY_LENGTHS_KEPT, &EMPTY_DISPATCH, &COLD_DOUBLES, &FEW_AWAKE, &LOOK_FREE, &TAIL_FIRST, &FULL_PC, &FAR_BEAT, &FAR_RATES, &SUN_BIAS_HIGH, &WIDE_SPARE, &PIPELINES_BY_PLACE] {
            assert!(matches!(part.when, When::Never), "{}", part.word);
        }
        // (Five minute drives on an RTX 4070, 31 Dec 2026: 54.4 frames a second without, 55.1 and 56.0 with them.)
        for part in [&ROWS_ASKED, &WRITES_THROUGH, &EMPTY_MESH, &RAY_GATHER] {
            assert!(matches!(part.when, When::Always), "{}", part.word);
        }
        assert!(matches!(FEW_LOOK.when, When::FourOnWine));
        if ["XIAOHU_NATIVE_PC_FEW_LOOK", "XIAOHU_NATIVE_PC_PARTS"].iter().all(|n| std::env::var_os(n).is_none()) {
            assert_eq!(FEW_LOOK.wanted(), xiaohu_native_core::few::on_wine() && xiaohu_native_core::few::four_threads());
        }
        // (These come together, and only when they are asked for.)
        for part in [&RAY_AHEAD, &WORLD_JOBS] {
            assert!(matches!(part.when, When::InTheSet), "{}", part.word);
            if [part.switch, "XIAOHU_NATIVE_FEW_CORES_SET", "XIAOHU_NATIVE_PC_PARTS"].iter().all(|n| std::env::var_os(n).is_none()) {
                assert!(!part.wanted(), "{}", part.word);
            }
        }
        assert!(matches!(KEEP_YIELD.when, When::WithFew));
        if [KEEP_YIELD.switch, "XIAOHU_NATIVE_PC_PARTS"].iter().all(|n| std::env::var_os(n).is_none()) {
            assert_eq!(KEEP_YIELD.wanted(), xiaohu_native_core::few::twelve_or_fewer());
        }
    }

    /// Measured, and dearer than what they are for.
    #[test]
    fn what_cost_frames_is_not_there_by_itself() {
        for part in [&QUEUE_TURN, &LOCK_LOOP] {
            assert!(matches!(part.when, When::Never), "{}", part.word);
        }
    }

    #[test]
    fn no_two_parts_go_together() {
        for a in 0..MOST {
            assert_eq!((0..PAIRS).filter(|&pair| on(pair, a)).count(), 6, "{a}");
            for b in 0..a {
                assert_eq!((0..PAIRS).filter(|&pair| on(pair, a) == on(pair, b)).count(), 6, "{a} and {b}");
            }
        }
    }

    /// Three parts of which two change something, a game that gets slower all the time, and a menu now and then.
    #[test]
    fn each_parts_share_is_found_in_one_run() {
        const FRAMES: u32 = 40;
        let mut turns = Turns::new(3);
        let mut noise = 7u32;
        for n in 0..FRAMES * 24 * 20 {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let on = [0, 1, 2].map(|part| turns.on(part, FRAMES));
            let ms = 20.0 + f64::from(n) * 1e-4 + f64::from(noise >> 16) / 65536.0 - if on[0] { 1.5 } else { 0.0 } + if on[2] { 0.4 } else { 0.0 };
            let took = if n % 5_000 == 4_999 { Duration::from_secs(9) } else { Duration::from_secs_f64(ms / 1000.0) };
            turns.one(took, FRAMES);
        }
        assert_eq!(turns.rounds, 20);
        for (part, is) in [-1.5, 0.0, 0.4].into_iter().enumerate() {
            let (longer, error) = turns.says(part).unwrap();
            assert!((longer - is).abs() < 0.06 && error < 0.06, "{part}: {longer} give or take {error}, and it is {is}");
        }
        // As many frames with it as without.
        for [without, with] in &turns.times {
            let [without, with] = [without, with].map(|times| times.iter().sum::<u32>());
            assert!(without.abs_diff(with) < 20, "{without} {with}");
        }
    }

    #[test]
    fn a_round_with_a_long_menu_in_it_says_nothing() {
        const FRAMES: u32 = 30;
        let mut turns = Turns::new(1);
        for n in 0..FRAMES * 24 * 3 {
            let menu = (100..160).contains(&n);
            turns.one(Duration::from_millis(if menu { 400 } else { 20 }), FRAMES);
        }
        assert_eq!(turns.rounds, 2);
        assert_eq!(no_longer(&turns.times[0][0], 990), 20.0);
    }
}
