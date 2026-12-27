//! Things that ride: luggage on a roof, crates on a truck, a tool in a hand.
//!
//! The recorder writes them down as loose things, without what carries them. So a thing that
//! moves is shown only together with a car or a person of the scene that it is on or at, and
//! otherwise not at all; a thing that stands on the ground stays, also when it is kicked or
//! run over: then it rolls or falls over, which no luggage does. The same for the living
//! world: with a car the scene hides, its load goes out of sight.

use xiaohu_core::mod_api::{ACTOR_PED, ACTOR_VEHICLE, SceneTransform};

use super::natives;

/// Farther than this from where it stood first, it has moved.
const MOVED_M: f32 = 0.3;
/// A thing that stood and then leans over by more than this (20 degrees) was hit or rolls.
const FELL_COS: f32 = 0.94;
/// So many ticks in which others moved and it did not: it stands.
const STANDS_AFTER_TICKS: u8 = 15;

fn on(name: &str) -> bool {
    std::env::var(name).as_deref() != Ok("0")
}

/// `XIAOHU_EDITOR_SCENE_LOADS=0`: recorded things ride alone, as before.
pub static SCENE_LOADS: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| on("XIAOHU_EDITOR_SCENE_LOADS"));
/// `XIAOHU_EDITOR_THEATRE_LOADS=0`: the loads of hidden cars stay in the air, as before.
pub static THEATRE_LOADS: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| on("XIAOHU_EDITOR_THEATRE_LOADS"));

/// `at` as seen from `from`: to the right, ahead, up.
fn seen_from(from: &SceneTransform, at: [f32; 3]) -> [f32; 3] {
    let d = [at[0] - from.pos[0], at[1] - from.pos[1], at[2] - from.pos[2]];
    from.axes.map(|a| a[0] * d[0] + a[1] * d[1] + a[2] * d[2])
}

/// `at` is on, in or behind the car, or in reach of the person. The next lane is not.
pub fn is_at(kind: u32, carrier: &SceneTransform, at: [f32; 3]) -> bool {
    let [x, y, z] = seen_from(carrier, at);
    match kind {
        ACTOR_VEHICLE => x.abs() <= 1.6 && y.abs() <= 5.5 && (-1.2..=3.5).contains(&z),
        ACTOR_PED => x.hypot(y) <= 1.2 && (-1.2..=1.5).contains(&z),
        _ => false,
    }
}

/// As `is_at`, and clear of the ground: what stands beside a parked car is no load.
pub fn is_load_of(kind: u32, carrier: &SceneTransform, at: [f32; 3]) -> bool {
    let z = seen_from(carrier, at)[2];
    let clear = match kind {
        ACTOR_VEHICLE => z >= -0.1,
        _ => z >= -0.5,
    };
    clear && is_at(kind, carrier, at)
}

/// What is known of one recorded thing while it is played back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rider {
    first_at: Option<[f32; 3]>,
    last_at: [f32; 3],
    last_mark: f64,
    still_ticks: u8,
    rides: bool,
    /// Its up when it was seen to stand by itself.
    stood_up: Option<[f32; 3]>,
    fell: bool,
}

impl Rider {
    /// One tick: it is at `place`, `carried` by somebody who is shown. `mark` is another
    /// number whenever somebody of the scene has moved. Returns whether it is to be seen.
    pub fn is_shown(&mut self, place: &SceneTransform, carried: bool, mark: f64) -> bool {
        let (at, up) = (place.pos, place.axes[2]);
        if let Some(stood) = self.stood_up {
            let cos: f32 = (0..3).map(|k| stood[k] * up[k]).sum();
            self.fell |= cos < FELL_COS;
        }
        if carried {
            *self = Self {
                first_at: Some(at),
                last_at: at,
                last_mark: mark,
                stood_up: self.stood_up,
                fell: self.fell,
                ..Self::default()
            };
            return true;
        }
        let first = *self.first_at.get_or_insert(at);
        if natives::dist3(first, at) > MOVED_M {
            self.rides = true;
        }
        if self.last_at == at && self.last_mark != mark {
            self.still_ticks = self.still_ticks.saturating_add(1);
        }
        (self.last_at, self.last_mark) = (at, mark);
        let stands = !self.rides && self.still_ticks >= STANDS_AFTER_TICKS;
        if stands && self.stood_up.is_none() {
            self.stood_up = Some(up);
        }
        stands || self.fell
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a bridge, 25 degrees to the left of north.
    fn car(along: f32) -> SceneTransform {
        let (s, c) = (0.4226f32, 0.9063f32);
        SceneTransform {
            axes: [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
            pos: [-2250.0 - s * along, -4850.0 + c * along, 26.4],
        }
    }
    fn beside(c: &SceneTransform, right: f32, ahead: f32, up: f32) -> [f32; 3] {
        std::array::from_fn(|k| {
            c.pos[k] + right * c.axes[0][k] + ahead * c.axes[1][k] + up * c.axes[2][k]
        })
    }

    fn level(pos: [f32; 3]) -> SceneTransform {
        SceneTransform { pos, ..car(0.0) }
    }

    #[test]
    fn a_load_is_on_its_car_and_not_on_the_one_in_the_next_lane() {
        let c = car(0.0);
        assert!(is_at(ACTOR_VEHICLE, &c, beside(&c, 0.5, -1.8, 0.9)));
        assert!(!is_at(ACTOR_VEHICLE, &c, beside(&c, 3.0, -1.8, 0.9)));
        assert!(!is_at(ACTOR_VEHICLE, &c, beside(&c, 0.0, -9.0, 0.9)));
        assert!(is_load_of(ACTOR_VEHICLE, &c, beside(&c, 0.0, 0.0, 1.4)));
        assert!(!is_load_of(ACTOR_VEHICLE, &c, beside(&c, 1.4, 1.0, -0.5)));
        assert!(is_load_of(ACTOR_PED, &c, beside(&c, 0.3, 0.3, 0.1)));
        assert!(!is_load_of(ACTOR_PED, &c, beside(&c, 0.3, 0.3, -1.0)));
    }

    #[test]
    fn luggage_without_its_car_is_never_seen_and_a_cone_is() {
        let (mut luggage, mut cone, mut late) = (Rider::default(), Rider::default(), Rider::default());
        let post = beside(&car(30.0), 4.0, 0.0, -0.5);
        for tick in 0..60u8 {
            let c = car(f32::from(tick) * 0.4);
            let on_top = beside(&c, 0.0, 0.0, 1.4);
            assert!(!luggage.is_shown(&level(on_top), false, f64::from(tick)));
            assert_eq!(cone.is_shown(&level(post), false, f64::from(tick)), tick >= 15);
            // Its car comes into the scene later.
            assert_eq!(late.is_shown(&level(on_top), tick >= 20, f64::from(tick)), tick >= 20);
        }
        // Waiting at a light it does not appear either.
        for tick in 60..120u8 {
            let at = beside(&car(60.0), 0.0, 0.0, 1.4);
            assert!(!luggage.is_shown(&level(at), false, f64::from(tick)));
        }
    }

    /// Turned over a level axis by `angle`.
    fn leaning(pos: [f32; 3], angle: f32) -> SceneTransform {
        let (s, c) = angle.sin_cos();
        SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]],
            pos,
        }
    }

    #[test]
    fn a_cone_that_is_run_over_and_a_ball_that_is_kicked_stay_in_sight() {
        let (mut cone, mut ball) = (Rider::default(), Rider::default());
        let (spot, mut seen) = ([10.0, 0.0, 0.0], [0u32; 2]);
        for tick in 0..90u8 {
            let (t, mark) = (f32::from(tick), f64::from(tick));
            // The car is over the cone from tick 30 to 45 and throws it 4 m on.
            let over = (30..45).contains(&tick);
            let away = ((t - 30.0) * 0.15).clamp(0.0, 4.0);
            let cone_now = leaning([10.0 + away, 0.0, 0.0], away.min(1.5));
            seen[0] += u32::from(cone.is_shown(&cone_now, over, mark));
            // A ball of 11 cm turns once in 70 cm.
            let rolled = ((t - 30.0) * 0.2).max(0.0);
            let ball_now = leaning([spot[0], rolled, 0.11], -rolled / 0.11);
            seen[1] += u32::from(ball.is_shown(&ball_now, false, mark));
        }
        assert!(seen.iter().all(|&n| n >= 72), "{seen:?} of 75");
    }

    #[test]
    fn in_a_scene_that_stands_still_nothing_is_decided() {
        let mut thing = Rider::default();
        for _ in 0..100 {
            assert!(!thing.is_shown(&level([1.0, 2.0, 3.0]), false, 7.0));
        }
        assert!(thing.is_shown(&level([1.0, 2.0, 3.0]), true, 7.0));
    }
}
